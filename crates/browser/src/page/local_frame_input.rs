//! LocalFrame EventHandler assembly. Chromium event_handler.cc forwards mouse
//! input to the hit local child; KeyboardEventManager uses the focused Frame.
//! Document/Interaction/Layout owners remain resident in the same Page domain.
use super::local_frame::{LocalFrame, FrameTree};
use super::pointer_geometry::ClientOwners;
use super::*;
use foundation::LayoutUnit;
use interaction::embedder::event_handler::MouseFrameGeometry;
use interaction::embedder::hit_test::{HitTestLocation, PagePointerGeometry};

/// The pointer geometry of a child frame's Document `runtime`, until
/// NativeEventHandlerEmbedding binds the frame's `FrameClient` itself.
pub(super) struct ChildInputGeometry;
impl ChildInputGeometry {
    pub(super) fn new(frame: &Rc<LocalFrame>, runtime: &Rc<FrameDocument>) -> Rc<FrameClient> {
        ChildFrameClient(frame, runtime)
    }
}

/// The client of `frame` bound to its Document `runtime`, which may not be
/// installed as the frame's current Document yet (FrameClient::For binds the
/// current one).
pub(super) fn ChildFrameClient(frame: &Rc<LocalFrame>, runtime: &Rc<FrameDocument>) -> Rc<FrameClient> {
    Rc::new(FrameClient {
        frame: Rc::downgrade(frame),
        document: Some(Rc::downgrade(runtime)),
    })
}

/// The frame, its Document and its Page while the client's Document is the
/// frame's current one.
fn MouseOwners(client: &FrameClient) -> Option<(Rc<LocalFrame>, Rc<FrameDocument>, Rc<PageState>)> {
    let (frame, doc) = ClientOwners(client).ok()?;
    let page = frame.Page()?;
    Some((frame, doc, page))
}

/// LocalFrameView / LocalFrame facts for native MouseEvent initialization,
/// drag and autoscroll. Layout remains the owner of zoom and scroll state.
impl MouseFrameGeometry for FrameClient {
    fn AcceptsLoadDrops(&self) -> bool {
        MouseOwners(self).is_some_and(|(_, _, page)| page.client.borrow().AcceptsLoadDrops())
    }
    fn LoadDroppedURL(&self, url: &str, foreground: bool, user_activation: bool) {
        let Some((_, _, state)) = MouseOwners(self) else {
            return;
        };
        // DragController::PerformDrag navigates the local root, opening the
        // first dropped URL in the foreground and later URLs in background.
        let Some(main) = state.FrameTree().main_frame.CurrentDocument() else {
            return;
        };
        let origin = main
            .document
            .borrow()
            .GetDocument()
            .SecurityContext()
            .Origin()
            .DeriveNewOpaqueOrigin();
        let request = DropNavigationRequest {
            request: URLRequest {
                url: url.to_owned(),
                navigation: Some(navigation_history::NavigationRequestMetadata {
                    load_type: navigation_history::FrameLoadType::Standard,
                    history_item: None,
                    back_entries: Arc::from([]),
                    forward_entries: Arc::from([]),
                    navigation_api_state: None,
                    navigation_type: navigation_history::WebNavigationType::Other,
                    is_browser_initiated: false,
                    had_transient_user_activation: user_activation,
                    requestor_origin: Some(navigation_history::RequestorOrigin::Opaque(
                        origin.OpaqueNonce().expect("unique opaque drop origin"),
                    )),
                    propagated_text_fragment_token: None,
                    internal_scroll_to_text_fragment: None,
                }),
                ..Default::default()
            },
            foreground,
        };
        state.client.borrow_mut().DidRequestDropNavigation(&request);
    }
    fn EnumerateDroppedDirectory(&self, target: u64, directory: Arc<fileapi::File>) -> bool {
        // Rechrom: the PageClient's directory enumeration replies reach the
        // main frame's Document only; a child frame keeps Blink's default.
        if !self.IsMainFrame() {
            return false;
        }
        let Some((_, doc, state)) = MouseOwners(self) else {
            return false;
        };
        static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let request_id = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let document_identity = doc
            .document
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        doc.directory_drop_requests
            .borrow_mut()
            .insert(target, request_id);
        let accepted =
            state
                .client
                .borrow()
                .EnumerateDroppedDirectory(DirectoryEnumerationRequest {
                    request_id,
                    document_identity,
                    target,
                    directory,
                });
        if !accepted {
            doc.directory_drop_requests.borrow_mut().remove(&target);
        }
        accepted
    }
    fn DragTargetStateChanged(&self) {
        let Some((frame, _, state)) = MouseOwners(self) else {
            return;
        };
        // DOM's upload button already owns the source active-state style
        // mutation. The main frame's lifecycle is the Page's; a child
        // schedules its own Document's lifecycle through its frame.
        if self.IsMainFrame() {
            state.InvalidateStylePreservingGeometry();
        } else {
            frame.MarkNavigationDirty();
        }
    }

    // Drag images paint through the local root's PaintController
    // (LocalFrameView::PaintOutsideOfLifecycle); Rechrom's child frames have
    // no drag-image recording yet and keep the default (no image).
    fn NodeDragImage(
        &self,
        node: u64,
    ) -> io::Result<
        Option<Arc<interaction::embedder::drag::DragImageBitmap>>,
    > {
        if !self.IsMainFrame() {
            return Ok(None);
        }
        let Some((_, _, page)) = MouseOwners(self) else {
            return Ok(None);
        };
        PageMouseFrameGeometry(Rc::downgrade(&page)).NodeDragImage(node)
    }
    fn SelectionDragOverlay(
        &self,
    ) -> io::Result<interaction::embedder::drag::DragOverlay> {
        if !self.IsMainFrame() {
            return Ok(Default::default());
        }
        let Some((_, _, page)) = MouseOwners(self) else {
            return Ok(Default::default());
        };
        PageMouseFrameGeometry(Rc::downgrade(&page)).SelectionDragOverlay()
    }
    fn ResourceDragImage(
        &self,
        node: u64,
        size: (i32, i32),
    ) -> io::Result<
        Option<Arc<interaction::embedder::drag::DragImageBitmap>>,
    > {
        if !self.IsMainFrame() {
            return Ok(None);
        }
        let Some((_, _, page)) = MouseOwners(self) else {
            return Ok(None);
        };
        PageMouseFrameGeometry(Rc::downgrade(&page)).ResourceDragImage(node, size)
    }
    fn LinkDragImage(
        &self,
        url: &str,
        label: &[u16],
    ) -> io::Result<
        Option<Arc<interaction::embedder::drag::DragImageBitmap>>,
    > {
        if !self.IsMainFrame() {
            return Ok(None);
        }
        let Some((_, _, page)) = MouseOwners(self) else {
            return Ok(None);
        };
        PageMouseFrameGeometry(Rc::downgrade(&page)).LinkDragImage(url, label)
    }

    fn HasContentLayout(&self) -> bool {
        let Some((_, doc, _)) = MouseOwners(self) else {
            return false;
        };
        // Rechrom: the main frame answers from its logical scroll LayoutView;
        // a child frame from its resident LayoutView.
        if self.IsMainFrame() {
            doc.layout
                .borrow()
                .Scroll()
                .LogicalScrollLayoutView()
                .is_some()
        } else {
            MouseFrameGeometry::HasFrameView(self)
        }
    }
    fn DragFrameToViewport(&self, point: gfx::Point) -> Option<gfx::Point> {
        // LocalFrameView::ConvertToRootFrame, then VisualViewport::
        // RootFrameToViewport.
        let point = MouseFrameGeometry::NonLocatedPointToRootFrame(self, point)?;
        let (_, _, page) = MouseOwners(self)?;
        let point = page
            .web_view_zoom
            .borrow()
            .RootFrameToViewport(gfx::PointF::new(point.x() as f32, point.y() as f32));
        Some(gfx::Point::new(
            point.x().round() as i32,
            point.y().round() as i32,
        ))
    }

    fn AutoscrollLayoutForNode(
        &self,
        node: u64,
    ) -> Option<Rc<dyn interaction::embedder::event_handler::AutoscrollLayout>>
    {
        super::mouse_autoscroll::LayoutForNode(
            super::local_frame_scroll::ClientScrollOwner(self),
            node,
        )
    }
    fn ScheduleAutoscrollAnimation(&self) {
        if let Some((_, _, page)) = MouseOwners(self) {
            page.animation_begin_frame_requested.set(true);
        }
    }

    fn StartSystemDrag(
        &self,
        request: interaction::embedder::drag::SystemDragRequest,
    ) -> interaction::embedder::drag::SystemDragSupport {
        // Rechrom: only the main frame's drags reach the PageClient yet.
        if !self.IsMainFrame() {
            return interaction::embedder::drag::SystemDragSupport::Unsupported;
        }
        let Some((_, _, state)) = MouseOwners(self) else {
            return interaction::embedder::drag::SystemDragSupport::Unsupported;
        };
        let result = state.client.borrow().StartSystemDrag(request);
        result
    }
    fn WithLayoutOutput(&self, read: &mut dyn FnMut(layout::result::LayoutOutput<'_>)) -> bool {
        let Some((frame, doc, page)) = MouseOwners(self) else {
            return false;
        };
        // Document::UpdateStyleAndLayout for the frame's Document.
        page.EnsureFrameLayout(frame.state.Identity());
        let _document_lease = super::LeaseLayoutDocument(&doc.document);
        let layout = doc.layout.borrow();
        let Some(output) = layout.Query().Output() else {
            return false;
        };
        read(output);
        true
    }
    fn SimulatedClickRootFrameCenter(
        &self,
        node: u64,
    ) -> Option<(foundation::PhysicalOffset, f32)> {
        let (frame, doc, _) = MouseOwners(self)?;
        let (point, zoom) = {
            let layout = doc.layout.borrow();
            let object = layout.Pointer().MouseCoordinateLayout(node)?;
            layout.Pointer().SimulatedClickRootFrameCenter(&object)?
        };
        // The root frame view's coordinates are root-frame coordinates
        // (LocalFrameView::ConvertToRootFrame, ParentFrameView() == nullptr).
        if self.IsMainFrame() {
            return Some((point, zoom));
        }
        let point = frame.Tree()?.MapChildPoint(
            &frame,
            gfx::PointF::new(point.left.ToFloat(), point.top.ToFloat()),
        );
        Some((
            foundation::PhysicalOffset::new(
                LayoutUnit::FromFloatRound(point.x()),
                LayoutUnit::FromFloatRound(point.y()),
            ),
            zoom,
        ))
    }
    fn HasFrameView(&self) -> bool {
        MouseOwners(self).is_some_and(|(_, doc, _)| {
            doc.document.borrow().GetDocument().IsActive()
                && doc.layout.borrow().Query().Output().is_some()
        })
    }

    fn LayoutZoomFactor(&self) -> Option<f32> {
        let (_, doc, _) = MouseOwners(self)?;
        let zoom = doc.constraints.borrow().layout_zoom_factor as f32;
        Some(zoom)
    }

    fn DevicePixelRatio(&self) -> Option<f64> {
        let (_, doc, _) = MouseOwners(self)?;
        let device_pixel_ratio = doc.constraints.borrow().device_pixel_ratio;
        Some(device_pixel_ratio)
    }

    fn LayoutViewportScrollOffset(&self) -> Option<(i32, i32)> {
        let (_, doc, _) = MouseOwners(self)?;
        let offset = doc
            .layout
            .borrow()
            .Pointer().MouseLayoutViewportScrollOffsetInt();
        offset
    }

    fn HasLayoutObject(&self, node_id: u64) -> bool {
        MouseOwners(self).is_some_and(|(_, doc, _)| {
            doc.layout
                .borrow()
                .EventRegistry()
                .EventRegistryLayout(Some(node_id))
                .is_some()
        })
    }

    fn IsUserScrollable(&self, node_id: u64) -> bool {
        MouseOwners(self).is_some_and(|(_, doc, _)| {
            let _document_lease = super::LeaseLayoutDocument(&doc.document);
            let engine = doc.layout.borrow();
            let result = engine
                .Query().Output()
                .and_then(|output| output.Node(node_id))
                .is_some_and(|node| node.FocusNavigationFacts().is_user_scrollable);
            result
        })
    }

    fn IsCanvasLayoutObject(&self, node_id: u64) -> bool {
        MouseOwners(self).is_some_and(|(_, doc, _)| {
            let _document_lease = super::LeaseLayoutDocument(&doc.document);
            let engine = doc.layout.borrow();
            let result = engine
                .Query().Output()
                .and_then(|output| output.Node(node_id))
                .is_some_and(|node| node.FocusNavigationFacts().is_canvas);
            result
        })
    }

    fn ConvertFromRootFrame(
        &self,
        point: interaction::input_events::web::PointF,
    ) -> Option<interaction::input_events::web::PointF> {
        if !MouseFrameGeometry::HasFrameView(self) {
            return None;
        }
        // LocalFrameView::ConvertFromRootFrame through the parent frame
        // views; the identity for the root view (ParentFrameView() ==
        // nullptr).
        let frame = self.Frame()?;
        frame
            .Tree()?
            .RootPointToFrameFloat(frame.state.Identity(), point)
    }

    fn RootFrameToViewport(
        &self,
        point: gfx::PointF,
    ) -> Option<gfx::PointF> {
        if !MouseFrameGeometry::HasFrameView(self) {
            return None;
        }
        let (_, _, page) = MouseOwners(self)?;
        let point = page.web_view_zoom.borrow().RootFrameToViewport(point);
        Some(point)
    }

    fn NonLocatedContextMenuCoordinates(&self) -> Option<interaction::embedder::event_handler::NativeContextMenuFrameCoordinates>{
        if !MouseFrameGeometry::HasFrameView(self) {
            return None;
        }
        let (_, _, state) = MouseOwners(self)?;
        let widget = state.context_menu_widget_geometry.get()?;
        let constraints = state.constraints.borrow();
        // The local root's widget and VisualViewport, which currently has no
        // pinch scale/offset, as recorded by the same compositor metadata
        // producer. Only the main frame is the outermost main frame.
        let coordinates = interaction::embedder::event_handler::NativeContextMenuFrameCoordinates {
            visual_viewport_offset: gfx::PointF::default(),
            visual_viewport_scale: 1.0,
            visual_viewport_size: gfx::Size::new(
                (constraints.available_size.width * constraints.layout_zoom_factor).round() as i32,
                (constraints.available_size.height * constraints.layout_zoom_factor).round() as i32,
            ),
            widget_screen_origin_dip: widget.screen_origin_dip,
            blink_to_dip_scale: widget.blink_to_dip_scale,
            outermost_main_frame: self.IsMainFrame(),
        };
        coordinates.IsValid().then_some(coordinates)
    }
    fn NonLocatedRectFromRootFrame(
        &self,
        rect: gfx::Rect,
    ) -> Option<gfx::Rect> {
        // LocalFrameView::ConvertFromRootFrame of the rect's corners (the
        // identity for the root view).
        let points = [
            (rect.x(), rect.y()),
            (rect.right(), rect.y()),
            (rect.x(), rect.bottom()),
            (rect.right(), rect.bottom()),
        ]
        .map(|(x, y)| {
            MouseFrameGeometry::ConvertFromRootFrame(self, gfx::PointF::new(x as f32, y as f32))
        })
        .into_iter()
        .collect::<Option<Vec<_>>>()?;
        let left = points
            .iter()
            .map(|point| point.x())
            .fold(f32::INFINITY, f32::min)
            .floor();
        let top = points
            .iter()
            .map(|point| point.y())
            .fold(f32::INFINITY, f32::min)
            .floor();
        let right = points
            .iter()
            .map(|point| point.x())
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil();
        let bottom = points
            .iter()
            .map(|point| point.y())
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil();
        Some(gfx::Rect::new(
            gfx::Point::new(left as i32, top as i32),
            gfx::Size::new((right - left) as i32, (bottom - top) as i32),
        ))
    }
    fn NonLocatedPointToRootFrame(
        &self,
        point: gfx::Point,
    ) -> Option<gfx::Point> {
        // LocalFrameView::ConvertToRootFrame: the root view
        // (ParentFrameView() == nullptr) is the identity.
        if self.IsMainFrame() {
            return MouseFrameGeometry::HasFrameView(self).then_some(point);
        }
        let (frame, _, _) = MouseOwners(self)?;
        let result = frame
            .Tree()?
            .MapChildPoint(&frame, gfx::PointF::new(point.x() as f32, point.y() as f32));
        Some(gfx::Point::new(
            result.x().round() as i32,
            result.y().round() as i32,
        ))
    }
    fn NonLocatedRectToRootFrame(
        &self,
        rect: gfx::Rect,
    ) -> Option<gfx::Rect> {
        if self.IsMainFrame() {
            return MouseFrameGeometry::HasFrameView(self).then_some(rect);
        }
        let (frame, _, _) = MouseOwners(self)?;
        let rect = frame.Tree()?.MapChildRect(
            &frame,
            gfx::RectF::new(
                gfx::PointF::new(rect.x() as f32, rect.y() as f32),
                gfx::SizeF::new(rect.width() as f32, rect.height() as f32),
            ),
        );
        Some(gfx::Rect::new(
            gfx::Point::new(rect.x().floor() as i32, rect.y().floor() as i32),
            gfx::Size::new(rect.width().ceil() as i32, rect.height().ceil() as i32),
        ))
    }

    fn PointerLockPosition(
        &self,
    ) -> Option<(
        interaction::input_events::web::PointF,
        interaction::input_events::web::PointF,
    )> {
        // Browser has no pointer-lock controller owner yet.
        None
    }
}

impl FrameDocument {
    pub(super) fn BindNativeInput(
        self: &Rc<Self>,
        frame: &Rc<LocalFrame>,
        engine: &interaction::Interaction<'static>,
    ) {
        super::select_control_host::ResidentSelectControlHost::Child(frame, self, engine);
        // The frame's LocalFrameView services, bound to this Document (it may
        // not be the frame's current Document yet).
        let client = ChildFrameClient(frame, self);
        engine.Bind(interaction::mutation::InteractionBinding::MouseFrameGeometry(Some(
            client.clone(),
        )));
        engine.Bind(interaction::mutation::InteractionBinding::PointerInput {
            geometry: client.clone(),
            controls: client,
        });
    }
    pub(super) fn CompleteNoScriptFormSubmissions(
        self: &Rc<Self>,
        frame: &Rc<LocalFrame>,
        engine: &interaction::Interaction<'_>,
    ) {
        if self.Window().is_some() {
            return;
        }
        let Some(owner) = self.frame_interaction.get() else {
            return;
        };
        loop {
            let Some(submission) = owner.pending_submissions.borrow_mut().pop_front() else {
                break;
            };
            if !frame.IsCurrentRuntime(self) {
                break;
            }
            frame.EnsureFocusLayout(self);
            let document = self.document.Handle();
            let prepared = {
                let layout = self.layout.borrow();
                layout.Query().Output().map(|output| {
                    engine.ResumeFormSubmission(
                        &document,
                        submission.token,
                        interaction::embedder::editing::PreparedEditingGeometry::new(
                            output,
                        ),
                    )
                })
            };
            match prepared {
                Some(Ok(Some(interaction::output::PrepareFormEntryListResult::Ready(
                    pending,
                )))) => engine.FinishFormSubmission(&document, pending, submission.parameters),
                Some(Ok(None)) => {}
                Some(Err(error)) => frame.ApplyFrameInteractionEffect(
                    self,
                    &owner.pending_submissions,
                    interaction::output::InteractionEffect::FormSubmissionError(error),
                ),
                _ => {
                    if let Some(page) = frame.Page() {
                        page.client
                            .borrow_mut()
                            .DidFail("form submission has no prepared child layout output");
                    }
                }
            }
        }
    }
}

impl LocalFrame {
    pub(super) fn ApplyFrameInteractionEffect(
        &self,
        runtime: &Rc<FrameDocument>,
        pending: &Rc<RefCell<std::collections::VecDeque<interaction::output::PreparedFormSubmission>>>,
        effect: interaction::output::InteractionEffect,
    ) {
        let Some(domain) = self.Tree() else {
            return;
        };
        let Some(page) = self.Page() else {
            return;
        };
        match effect {
            interaction::output::InteractionEffect::MouseClickActivation { target_node_id } => {
                let document = runtime
                    .document
                    .borrow()
                    .GetDocument()
                    .RootHandle()
                    .Identity();
                page.client
                    .borrow_mut()
                    .DidDispatchClick(document, target_node_id);
            }
            interaction::output::InteractionEffect::SignalCloseWatchers => {
                domain.WithInputListeners(self.state.Identity(), |engine, document| {
                    engine
                        .SignalCloseWatchers(document)
                        .unwrap_or_else(|error| std::panic::panic_any(error))
                });
            }
            interaction::output::InteractionEffect::NotifyHistoryUserActivation(now) => {
                domain.NotifyHistoryUserActivation(self.state.Identity(), now)
            }
            interaction::output::InteractionEffect::ConsumeHistoryUserActivation => {
                domain.ConsumeHistoryUserActivation()
            }
            interaction::output::InteractionEffect::PrepareFormSubmission(submission) => {
                pending.borrow_mut().push_back(submission)
            }
            interaction::output::InteractionEffect::SubmitForm {
                parameters,
                entries,
            } => {
                let url = runtime
                    .document
                    .borrow()
                    .GetDocument()
                    .DocumentURL()
                    .to_owned();
                match crate::form_submission::BuildRequest(&url, &parameters, &entries) {
                    Ok(Some(request)) => domain.RouteTargetNavigation(
                        self.state.Identity(),
                        request,
                        parameters.scheduling.clone(),
                    ),
                    Ok(None) => {}
                    Err(error) => page.client.borrow_mut().DidFail(&error.to_string()),
                }
            }
            interaction::output::InteractionEffect::FormSubmissionError(error) => {
                if !matches!(
                    error,
                    interaction::output::FormDataAdmission::StaleSubmission { .. }
                ) {
                    page.client
                        .borrow_mut()
                        .DidFail(&format!("form submission: {error:?}"));
                }
            }
            interaction::output::InteractionEffect::CaptureMouseEventsToWidget(capture) => {
                page.client.borrow_mut().CaptureMouseEventsToWidget(capture)
            }
        }
    }
}

impl FrameTree {
    /// The host close-listener endpoint is registered exactly while at least
    /// one watcher is enabled. Clone the endpoint before synchronous dispatch.
    pub(super) fn SignalCloseWatchers(&self, token: u64) -> bool {
        let Some(document) = self.Document(token) else {
            return false;
        };
        let listener = document
            .borrow()
            .GetDocument()
            .PopupLifecycleState()
            .close_watcher_stack
            .close_listener
            .clone();
        if let Some(listener) = listener {
            listener();
            true
        } else {
            false
        }
    }
    // Frame::NotifyUserActivationInFrameTree: ancestors first, then every
    // accessible same-origin local frame. FrameTree remains the sole owner.
    pub(super) fn NotifyHistoryUserActivation(
        &self,
        source: u64,
        now: interaction::events::TimeTicks,
    ) {
        let notify = |token| {
            if let (Some(engine), Some(document)) =
                (self.FocusInteraction(token), self.Document(token))
            {
                engine
                    .Apply(
                        interaction::mutation::InteractionMutation::NotifyHistoryUserActivation(
                            now,
                        ),
                        interaction::mutation::TurnScope::Document(&document.Handle()),
                    )
                    .unwrap_or_else(|error| panic!("{error}"));
            }
        };
        let mut ancestor = Some(source);
        while let Some(token) = ancestor {
            notify(token);
            ancestor = if token == self.root {
                None
            } else {
                self.Frame(token).map(|frame| frame.parent)
            };
        }
        let Some(source_document) = self.Document(source) else {
            return;
        };
        let source_origin = source_document
            .borrow()
            .GetDocument()
            .SecurityContext()
            .Origin()
            .clone();
        let tokens: Vec<_> = std::iter::once(self.root)
            .chain(self.frames.borrow().keys().copied())
            .collect();
        for token in tokens {
            if let Some(document) = self.Document(token) {
                let accessible = weborigin::security::CanAccessSecurityOrigin(
                    source_origin.as_ref(),
                    document
                        .borrow()
                        .GetDocument()
                        .SecurityContext()
                        .Origin()
                        .as_ref(),
                );
                if accessible {
                    notify(token);
                }
            }
        }
    }
    // LocalFrame::ConsumeHistoryUserActivation consumes each live local frame,
    // preserving the separate UserActivationState and per-window stack owner.
    pub(super) fn ConsumeHistoryUserActivation(&self) {
        let tokens: Vec<_> = std::iter::once(self.root)
            .chain(self.frames.borrow().keys().copied())
            .collect();
        for token in tokens {
            if let (Some(interaction), Some(document)) =
                (self.FocusInteraction(token), self.Document(token))
            {
                interaction
                    .Apply(
                        interaction::mutation::InteractionMutation::ConsumeHistoryUserActivationForFrame,
                        interaction::mutation::TurnScope::Document(&document.Handle()),
                    )
                    .unwrap_or_else(|error| panic!("{error}"));
            }
        }
    }
    pub(super) fn WithInputListeners<T>(
        &self,
        token: u64,
        run: impl FnOnce(&interaction::Interaction<'_>, &interaction::mutation::InteractionDocument) -> T,
    ) -> Option<T> {
        let engine = self.FocusInteraction(token)?;
        let document = self.Document(token)?.Handle();
        let window = self
            .Frame(token)
            .and_then(|frame| frame.DomWindow())
            .filter(|window| Rc::ptr_eq(&window.document.Handle(), &document));
        let owner = if token == self.root {
            self.script_factory
                .get()
                .and_then(|factory| factory.RootInteraction())
        } else {
            window.as_ref().map(|window| window.interaction.clone())
        };
        let Some(owner) = owner else {
            return Some(run(&engine, &document));
        };
        let script = self.script_factory.get()?.script.upgrade()?;
        let realm = window
            .as_ref()
            .and_then(|window| window.realm.clone())
            .unwrap_or_else(|| script.borrow().Realm().clone());
        let mut script = script.borrow_mut();
        let mut run = Some(run);
        let mut result = None;
        let invocation = script.RuntimeMut().WithHostRuntime(&realm, &mut |runtime| {
            result = Some(owner.WithScriptRuntime(runtime, |scoped| {
                run.take().expect("one child input invocation")(scoped, &document)
            }));
        });
        invocation.unwrap_or_else(|error| std::panic::panic_any(error));
        result
    }
    /// Runs one engine turn for `token` with that frame's listeners in scope.
    pub(super) fn AdvanceInteraction(
        &self,
        token: u64,
        mutation: interaction::mutation::InteractionMutation<'_>,
    ) -> Result<interaction::output::InteractionResult, interaction::output::InteractionError>
    {
        let page = self
            .main_frame
            .Page()
            .ok_or(interaction::output::InteractionError::DetachedFrame)?;
        let document = self
            .Document(token)
            .ok_or(interaction::output::InteractionError::DetachedFrame)?
            .Handle();
        page.interaction_engine.Current().Advance(
            &token,
            mutation,
            interaction::mutation::TurnScope {
                document: &document,
                fragments: None,
            },
            &mut FrameDispatchHost {
                domain: self,
                token,
            },
        )
    }
    /// Complete explicit document effects after the root EventHandler has
    /// synchronously routed input. This lends the originating realm only;
    /// target selection and event/default processing stay in Interaction.
    pub(super) fn CompleteChildInputEffects(&self) {
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            let owner = runtime.frame_interaction.get().expect("child input owner");
            if owner.pending_submissions.borrow().is_empty() {
                continue;
            }
            let window = runtime.Window();
            if let Some(window) = window {
                self.WithInputListeners(frame.state.Identity(), |engine, _| {
                    window.interaction.CompleteFormSubmissions(engine)
                });
            } else {
                runtime.CompleteNoScriptFormSubmissions(&frame, &owner.engine);
            }
        }
    }
    pub(super) fn RootPointToFrameFloat(
        &self,
        token: u64,
        point: gfx::PointF,
    ) -> Option<gfx::PointF> {
        if token == self.root {
            return Some(point);
        }
        let frame = self.Frame(token)?;
        let point = self.RootPointToFrameFloat(frame.parent, point)?;
        self.WithParentLayout(&frame, |layout| {
            layout
                .Query().Output()?
                .Node(frame.state.Owner()?.Id())?
                .DocumentPointToEmbeddedContent(point)
        })
    }
    pub(super) fn HitInputTarget(
        &self,
        point: Offset,
    ) -> io::Result<Option<(Rc<LocalFrame>, u64)>> {
        let page = self
            .main_frame
            .Page()
            .ok_or_else(|| io::Error::other("detached local root"))?;
        let zoom = page.constraints.borrow().layout_zoom_factor;
        let location = HitTestLocation::FromPhysicalOffset(foundation::PhysicalOffset::new(
            LayoutUnit::from_f64(point.x * zoom),
            LayoutUnit::from_f64(point.y * zoom),
        ));
        // The main frame's EventHandler hit test (into child frame content).
        let hit = PagePointerGeometry::HitTest(
                &*FrameClient::For(&self.main_frame),
                location,
                interaction::embedder::hit_test::RequestType::kReadOnly
                    as u32,
            )
            .map_err(|error| io::Error::other(format!("local frame input hit: {error:?}")))?;
        let Some(node) = hit.result.InnerNode() else {
            return Ok(None);
        };
        let Some(id) = Some(node.Id()) else {
            return Ok(None);
        };
        let identity = node.Identity();
        Ok(self
            .frames
            .borrow()
            .values()
            .find(|frame| {
                frame.runtime.borrow().as_ref().is_some_and(|runtime| {
                    let owner = runtime.document.borrow();
                    let document = owner.GetDocument();
                    document
                        .FindNodeById(id)
                        .is_some_and(|node| document.NodeHandle(node).Identity() == identity)
                })
            })
            .cloned()
            .map(|frame| (frame, id)))
    }
    pub(super) fn TakeChildUnbufferedInputRequest(&self) -> bool {
        let mut requested = false;
        for frame in self.frames.borrow().values() {
            if let Some(engine) = self.FocusInteraction(frame.state.Identity()) {
                requested |= engine.TakeUnbufferedInputRequest();
            }
        }
        requested
    }
}

/// `DispatchHost` for one LocalFrame: enters the frame's Window realm so its
/// DOM listeners are in scope for the whole turn.
pub(super) struct FrameDispatchHost<'a> {
    pub(super) domain: &'a FrameTree,
    pub(super) token: u64,
}

impl interaction::mutation::DispatchHost for FrameDispatchHost<'_> {
    fn RunWithListeners(
        &mut self,
        _frame: &interaction::Interaction<'static>,
        turn: &mut dyn FnMut(&interaction::Interaction<'_>),
    ) {
        self.domain
            .WithInputListeners(self.token, |scoped, _| turn(scoped));
    }
}
