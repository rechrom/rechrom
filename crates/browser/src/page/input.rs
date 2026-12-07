//! Page input: host input dispatch, caret, cursor and the input-side setters.
use super::*;

/// Host input dispatch, caret and cursor.
impl Page {
    // cpp: browser/browser.cc:894-903
    pub fn Dispatch(
        &mut self,
        input: &::interaction::input_events::InputEvent,
    ) -> io::Result<::interaction::output::InteractionResult> {
        // Blink input dispatch runs on the Oilpan-owning main thread. Hit
        // testing editable text may materialize a ShapeResult while resolving
        // the caret offset, so the complete input/default-action lifecycle is
        // a managed-heap allocation boundary just like style and layout.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        self.FlushFrameInputs()?;
        // EventHandler hit testing enters resident PaintLayer/fragment owners.
        // Complete the Page lifecycle before lending that lease; queued input
        // already performs this barrier in FlushFrameInputs, while an immediate
        // input may arrive after a DOM/style mutation with no queued samples.
        self.CompleteLifecycleForImmediateInput()?;
        let started = browser_tracing::profile_input().then(std::time::Instant::now);
        let result = self.DispatchInputWithoutLifecycle(input)?;
        let dispatched = started.map(|start| start.elapsed());
        self.UpdateFrameAndStartVisibleDeferredImages()?;
        self.UpdateCursor();
        if let Some(start) = started {
            eprintln!(
                "page-input-profile dispatch_ms={:.3} lifecycle_cursor_ms={:.3}",
                dispatched.unwrap().as_secs_f64() * 1000.0,
                (start.elapsed() - dispatched.unwrap()).as_secs_f64() * 1000.0
            );
        }
        Ok(result)
    }
    pub(super) fn DispatchInputWithoutLifecycle(
        &mut self,
        input: &::interaction::input_events::InputEvent,
    ) -> io::Result<::interaction::output::InteractionResult> {
        self.DispatchInputWithoutLifecyclePacket(input, None)
    }

    /// One root-frame engine turn for a Page without a script realm: the
    /// frame's own listeners are in scope.
    pub(super) fn AdvanceRootInteractionWithoutScript(
        &self,
        mutation: interaction::mutation::InteractionMutation<'_>,
        fragments: PaintFragmentCursor<'_>,
    ) -> Result<interaction::output::InteractionResult, interaction::output::InteractionError>
    {
        let root = self.state.local_frames.get().expect("Page LocalFrame domain").root;
        self.state.interaction_engine.Advance(
            &root,
            mutation,
            interaction::mutation::TurnScope {
                document: &self.state.main.document.Handle(),
                fragments: Some(interaction::mutation::InteractionFragmentSource::new(
                    fragments,
                    &paint_skia::path_hit_test::SkiaPathHitTestFactory,
                )),
            },
            &mut interaction::mutation::NoScriptDispatchHost,
        )
    }
    pub(super) fn RecomputeMouseHoverStateWithoutLifecycle(&mut self) -> io::Result<()> {
        self.EnsureInteractionScrollOwners();
        let frame = self
            .frame
            .as_ref()
            .ok_or_else(|| io::Error::other("cannot update hover before the first frame"))?;
        let fragments = PaintFragmentCursor::FromHandle(&frame.fragments);
        if let Some(scripts) = &mut self.scripts {
            scripts.RecomputeMouseHoverState(fragments)?;
        } else {
            self.AdvanceRootInteractionWithoutScript(
                interaction::mutation::InteractionMutation::RecomputeMouseHoverState,
                fragments,
            )
            .map_err(|error| io::Error::other(format!("native synthetic hover: {error:?}")))?;
            self.state
                .CompleteFormSubmissions(&self.interaction, &self.state.main.document.Handle());
        }
        self.state
            .local_frames
            .get()
            .unwrap()
            .CompleteChildInputEffects();
        if self.interaction.TakeUnbufferedInputRequest()
            || self
                .state
                .local_frames
                .get()
                .unwrap()
                .TakeChildUnbufferedInputRequest()
        {
            self.MainThreadEventQueue().RequestUnbufferedInputEvents();
        }
        Ok(())
    }

    pub(super) fn DispatchInputWithoutLifecyclePacket(
        &mut self,
        input: &::interaction::input_events::InputEvent,
        packet: Option<interaction::input_events::BorrowedInputPacket<'_>>,
    ) -> io::Result<::interaction::output::InteractionResult> {
        self.DispatchInputWithoutLifecyclePacketFromBrowser(input, packet, false)
    }
    pub(super) fn DispatchInputWithoutLifecyclePacketFromBrowser(
        &mut self,
        input: &::interaction::input_events::InputEvent,
        packet: Option<interaction::input_events::BorrowedInputPacket<'_>>,
        browser_gesture_dispatched: bool,
    ) -> io::Result<::interaction::output::InteractionResult> {
        if let interaction::input_events::InputEvent::Gesture(gesture) = input {
            if self.external_compositor && !browser_gesture_dispatched {
                self.state
                    .PostCompositorTask(CompositorThreadTask::Gesture(gesture.clone()));
                return Ok(interaction::output::InteractionResult::default());
            }
            if self.interaction.WillHandleCursorControlGesture(gesture) {
                return Ok(interaction::output::InteractionResult { input_result: Some(interaction::output::WebInputEventResult::kHandledSuppressed), ..Default::default() });
            }
            if gesture.GetType() == interaction::input_events::web::Type::kGestureDoubleTap {
                self.HandleDoubleTapZoom(gesture)?;
                return Ok(interaction::output::InteractionResult { input_result: Some(interaction::output::WebInputEventResult::kHandledSystem), ..Default::default() });
            }
            if gesture.IsScrollEvent() {
                self.RouteGestureScrollToImpl(gesture)?;
                return Ok(interaction::output::InteractionResult::default());
            }
        }
        self.interaction.ValidateInput(input).map_err(|error| {
            io::Error::other(format!("required native interaction input port: {error:?}"))
        })?;
        if let ::interaction::input_events::InputEvent::Mouse(event) = input {
            self.cursor_position =
                if event.r#type == ::interaction::input_events::MouseEventType::kLeave {
                    None
                } else {
                    Some(event.position)
                };
        }

        // Chromium sends a non-blocking wheel gesture to cc first. DOM still
        // receives the same event, marked with the impl-thread disposition, so
        // its default action does not apply the delta a second time. Regions
        // with a cancelable listener are assigned wholly to the main thread.
        let dispatch_profile = browser_tracing::profile_input()
            .then(std::time::Instant::now);
        let mut routed_input = input.clone();
        let mut compositor_wheel = CompositorWheelResult::default();
        if let ::interaction::input_events::InputEvent::Wheel(wheel) = &mut routed_input {
            // A browser/compositor ingress may already carry the impl-thread
            // disposition.  DOM dispatch must observe that same event without
            // injecting its delta into cc a second time; the later typed
            // ScrollOffsetChanged acknowledgement reflects the actual result.
            if !self.external_compositor
                && !wheel.compositor_owned
                && wheel.compositor_ack.is_empty()
            {
                compositor_wheel = self.state.WithResidentSynchronousPresenter(
                    |presenter, main| presenter.Wheel(main, wheel),
                )?;
                wheel.compositor_owned = compositor_wheel.compositor_owned;
                wheel.compositor_nonblocking = compositor_wheel.dom_ack.is_none();
                if let Some(request) = compositor_wheel.dom_ack {
                    wheel.compositor_ack.push(request);
                }
            }
        }
        let compositor_done = dispatch_profile.map(|start| start.elapsed());

        self.EnsureInteractionScrollOwners();
        let frame = self
            .frame
            .as_ref()
            .ok_or_else(|| io::Error::other("cannot dispatch input before the first frame"))?;
        let fragments = PaintFragmentCursor::FromHandle(&frame.fragments);
        let result = if let Some(scripts) = &mut self.scripts {
            scripts.Dispatch(&routed_input, fragments, packet)?
        } else {
            let result = self.AdvanceRootInteractionWithoutScript(
                interaction::mutation::InteractionMutation::Input {
                    input: &routed_input,
                    packet,
                },
                fragments,
            );
            let result =
                result.map_err(|error| io::Error::other(format!("native input: {error:?}")))?;
            self.state
                .CompleteFormSubmissions(&self.interaction, &self.state.main.document.Handle());
            result
        };
        self.state
            .local_frames
            .get()
            .unwrap()
            .CompleteChildInputEffects();
        if self.interaction.TakeUnbufferedInputRequest()
            || self
                .state
                .local_frames
                .get()
                .unwrap()
                .TakeChildUnbufferedInputRequest()
        {
            self.MainThreadEventQueue().RequestUnbufferedInputEvents();
        }
        if packet.is_none() {
            self.MainThreadEventQueue().DidDispatchImmediateInput(input);
        }
        let dom_done = dispatch_profile.map(|start| start.elapsed());

        if self.state.scroll_finished_hover_dirty.replace(false) {
            self.hover_state_dirty = true;
        }

        if !result.default_prevented {
            if let ::interaction::input_events::InputEvent::Wheel(_) = &routed_input {
                if compositor_wheel.compositor_owned {
                    self.ApplyCompositorWheelEffects(compositor_wheel.effects)?;
                    if compositor_wheel.submitted {
                        self.PresentCompositorOnlyFrame();
                    }
                }
            }
        }
        if let ::interaction::input_events::InputEvent::Wheel(wheel) = &routed_input {
            // Production queued wheels ACK each original callback through
            // MainThreadEventQueue, including a detached/no-consumer packet.
            // Inline/direct ingress creates its cc request here instead.
            if packet.is_none() || !self.external_compositor {
                for acknowledgement in
                    ::interaction::output::WheelDOMAcknowledgements(wheel, result.default_prevented)
                {
                    self.RouteImplInput(InputToImpl::WheelDOMAcknowledgement {
                        request: acknowledgement.request,
                        default_prevented: acknowledgement.default_prevented,
                    })?;
                }
            }
        }
        if let (Some(start), Some(compositor), Some(dom)) =
            (dispatch_profile, compositor_done, dom_done)
        {
            if matches!(
                routed_input,
                ::interaction::input_events::InputEvent::Wheel(_)
            ) {
                eprintln!(
                    "page-wheel-dispatch-profile compositor_ms={:.3} dom_ms={:.3} reflect_ms={:.3} total_ms={:.3}",
                    compositor.as_secs_f64() * 1000.0,
                    (dom - compositor).as_secs_f64() * 1000.0,
                    (start.elapsed() - dom).as_secs_f64() * 1000.0,
                    start.elapsed().as_secs_f64() * 1000.0,
                );
            }
        }

        let restart = matches!(
            routed_input,
            ::interaction::input_events::InputEvent::Key(_)
                | ::interaction::input_events::InputEvent::TextInput(_)
                | ::interaction::input_events::InputEvent::Composition(_)
                | ::interaction::input_events::InputEvent::Focus(_)
        ) || matches!(&routed_input, ::interaction::input_events::InputEvent::Mouse(event)
                if event.r#type == ::interaction::input_events::MouseEventType::kDown);
        self.UpdateCaret(restart);
        Ok(result)
    }
    /// Host view activation is independent of the DOM's focused element.
    pub(crate) fn SetActive(&mut self, active: bool) -> io::Result<()> {
        if !active {
            self.interaction
                .Apply(
                    interaction::mutation::InteractionMutation::CaptureMouseEventsToWidget(false),
                    interaction::mutation::TurnScope::Document(&self.state.main.document.Handle()),
                )
                .unwrap_or_else(|error| panic!("{error}"));
        }
        if self.active != active || !self.active_state_published {
            self.active = active;
            self.active_state_published = true;
            self.state.page_focused.set(active);
            let document = self.state.main.document.Handle();
            self.interaction
                .Apply(
                    interaction::mutation::InteractionMutation::SetPageActive(active),
                    interaction::mutation::TurnScope::Document(&document),
                )
                .unwrap_or_else(|error| panic!("{error}"));
            if !active {
                self.state.HideValidationMessage();
            }
            self.UpdateCaret(true);
            self.UpdateFrameAndStartVisibleDeferredImages()?;
        }
        Ok(())
    }
    pub fn Caret(&self) -> Option<CaretGeometry> {
        self.CurrentPaintArtifact()
            .and_then(|artifact| artifact.caret)
    }
    pub fn TextInputState(&self) -> Option<interaction::queries::TextInputState> {
        self.interaction
            .Query()
            .TextInputState(&self.state.main.document.Handle())
    }
    pub(super) fn UpdateCaret(&mut self, restart: bool) {
        // Caret geometry can boundary-reshape a ShapeResult even when Layout is
        // otherwise current (for example the toolbar's first blink after native
        // activation). Some callers already own a lifecycle scope, but the
        // BeginFrame-only blink path does not.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        let drag_position = self.interaction.Query().DragCaretSelection().and_then(|selection| {
            self.state.EnsureLayoutOutput();
            let layout = self.state.main.layout.borrow();
            let document = self.state.main.document.borrow();
            let _document_lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
            interaction::embedder::editing::DragCaretForSelection(
                document.GetDocument(),
                layout.Query().Output()?,
                Some(selection),
            )
        });
        let mut drag = self.state.main.editing.drag_caret.borrow_mut();
        let previous_drag = drag.paint_state().map(|state| state.node_id);
        let drag_changed = drag.update(drag_position);
        let current_drag = drag.paint_state().map(|state| state.node_id);
        drop(drag);
        if drag_changed {
            let mut layout = self.state.main.layout.borrow_mut();
            let owner = self.state.main.document.borrow();
            for node_id in previous_drag
                .into_iter()
                .chain(current_drag)
                .collect::<HashSet<_>>()
            {
                layout.Apply(
                    owner.GetDocument(),
                    layout::mutation::LayoutMutation::SelectionPaint { node_id },
                );
            }
        }

        // FrameSelection::UpdateAppearance only asks Layout for caret geometry
        // when the active frame owns an editable or document selection. Flushing
        // style and layout unconditionally on every BeginFrame creates a new
        // layout-only paint sidecar before a transform/opacity animation can
        // update the resident PrePaint properties.
        let focused_node = self.state.main.interaction_state.borrow().focused_element;
        let has_document_selection = self.state.main.editing.selections.Document().is_some();
        let has_text_control_selection = self
            .interaction
            .Query()
            .HasTextInputState(&self.state.main.document.Handle());
        self.caret_focused_node = focused_node;
        let needs_caret_geometry =
            self.active && (has_text_control_selection || has_document_selection);
        let position = if needs_caret_geometry {
            self.state.EnsureLayoutOutput();
            let layout = self.state.main.layout.borrow();
            let document = self.state.main.document.borrow();
            let _document_lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
            layout.Query().Output().and_then(|output| {
                interaction::embedder::editing::FrameCaretForSelection(
                    document.GetDocument(),
                    output,
                    &self.state.main.editing.selections,
                    focused_node.map(dom::Element::Id),
                )
            })
        } else {
            None
        };
        let mut caret = self.state.main.editing.caret.borrow_mut();
        let previous_node = caret.paint_state().map(|state| state.node_id);
        let now = std::time::Instant::now();
        let changed = caret.update(position, now, restart);
        let paint_state = caret.paint_state();
        browser_tracing::instant(
            "input",
            "Page.CaretState",
            &[
                ("restart", restart as u8 as f64),
                ("geometry_needed", needs_caret_geometry as u8 as f64),
                ("position", position.is_some() as u8 as f64),
                ("enabled", caret.IsCaretEnabled() as u8 as f64),
                (
                    "visible",
                    paint_state.is_some_and(|state| state.visible) as u8 as f64,
                ),
                ("changed", changed as u8 as f64),
                (
                    "next_blink_ms",
                    caret.NextBlinkDeadline().map_or(-1.0, |deadline| {
                        deadline.saturating_duration_since(now).as_secs_f64() * 1000.0
                    }),
                ),
            ],
        );
        let current_node = paint_state.map(|state| state.node_id);
        let block_text_invalidations = caret.TakeBlockCaretTextInvalidations();
        drop(caret);
        if !block_text_invalidations.is_empty() {
            self.state
                .main.layout
                .borrow_mut()
                .Apply(self.state.main.document.borrow().GetDocument(), layout::mutation::LayoutMutation::Selection(
                    layout::queries::selection::SelectionMutation::InvalidateBlockCaretText {
                        anchors: &block_text_invalidations,
                    },
                ));
        }
        let revision = self.state.main.editing.selections.Revision();
        let selection_changed = self.selection_revision != revision;
        let current_document_selection = self.state.main.editing.selections.Document();
        let previous_document_selection = self.document_selection;
        self.selection_revision = revision;
        self.document_selection = current_document_selection;
        if selection_changed || previous_node != current_node {
            // layout_selection.cc:287-337 invalidates objects whose selection
            // state changed, plus a stable endpoint object when only its text
            // offset moved. Derive the same state from immutable fragment order;
            // Page still routes only owner ids through the typed Layout boundary.
            #[derive(Clone, Copy, PartialEq, Eq)]
            enum Membership {
                Start,
                End,
                StartAndEnd,
                Inside,
            }
            fn selected_membership(
                fragment: PaintFragmentCursor<'_>,
                selection: DocumentSelection,
                output: &mut HashMap<u64, Membership>,
            ) {
                let (start, end) = selection.Ordered();
                let order = fragment.paint.LogicalTreeOrder();
                if matches!(
                    fragment.ViewKind(),
                    FragmentKind::kText | FragmentKind::kGeneratedText
                ) && order >= start.tree_order
                    && order <= end.tree_order
                    && fragment.ViewNodeId() != 0
                {
                    let state = if order == start.tree_order && order == end.tree_order {
                        Membership::StartAndEnd
                    } else if order == start.tree_order {
                        Membership::Start
                    } else if order == end.tree_order {
                        Membership::End
                    } else {
                        Membership::Inside
                    };
                    output.insert(fragment.ViewNodeId(), state);
                }
                for child in fragment.Children() {
                    selected_membership(child, selection, output);
                }
            }
            let mut affected_nodes: Vec<u64> = [previous_node, current_node]
                .into_iter()
                .flatten()
                .filter(|node_id| *node_id != 0)
                .collect();
            if let Some(frame) = &self.frame {
                // A synchronous focus/edit dispatch can invalidate Layout after
                // the PageFrame was published but before this caret bookkeeping
                // runs.  The handle retains native ownership, not a promise that
                // its root still has committed Paint input. Chromium defers the
                // fragment membership walk to the next lifecycle update in this
                // state; endpoint owners below remain sufficient to invalidate
                // the old/new caret clients now.
                if let Some(fragments) = PaintFragmentCursor::TryFromHandle(&frame.fragments) {
                    let mut old_membership = HashMap::new();
                    let mut new_membership = HashMap::new();
                    if let Some(selection) = previous_document_selection {
                        selected_membership(fragments, selection, &mut old_membership);
                    }
                    if let Some(selection) = current_document_selection {
                        selected_membership(fragments, selection, &mut new_membership);
                    }
                    for node_id in old_membership.keys().chain(new_membership.keys()) {
                        if old_membership.get(node_id) != new_membership.get(node_id) {
                            affected_nodes.push(*node_id);
                        }
                    }
                    if let (Some(old), Some(new)) =
                        (previous_document_selection, current_document_selection)
                    {
                        let (old_start, old_end) = old.Ordered();
                        let (new_start, new_end) = new.Ordered();
                        for (old_endpoint, new_endpoint) in
                            [(old_start, new_start), (old_end, new_end)]
                        {
                            if old_endpoint.node_id == new_endpoint.node_id
                                && old_endpoint.offset != new_endpoint.offset
                            {
                                affected_nodes.push(new_endpoint.node_id);
                            }
                        }
                    }
                }
            }
            let mut layout = self.state.main.layout.borrow_mut();
            let owner = self.state.main.document.borrow();
            affected_nodes.sort_unstable();
            affected_nodes.dedup();
            for node_id in affected_nodes {
                layout.Apply(
                    owner.GetDocument(),
                    layout::mutation::LayoutMutation::SelectionPaint { node_id },
                );
            }
        }
        if changed || selection_changed || drag_changed {
            self.editing_paint_dirty = true;
            // FrameCaret and CaretDisplayItemClient schedule paint
            // invalidation; moving/hiding the caret or changing a selection
            // does not make the text control need layout. Control-value DOM
            // mutations still invalidate geometry through ApplyDOMMutation.
            // Keep the completed fragment geometry for the paint-only pass.
            self.state.main.document.borrow_mut().InvalidatePaint();
            self.state.ScheduleVisualUpdate();
            // UpdateCursorFeedback runs after the immediate input lifecycle.
            // A composition-only or caret-only change can therefore be the
            // first work for the next visual update; explicitly schedule it
            // just as FrameCaret and LayoutSelection do in Blink.
            self.RequestBeginFrameIfNeeded();
        }
    }
    pub fn Cursor(&self) -> Cursor {
        self.state.interaction_engine.HitTesting().CurrentCursor()
    }
    /// Platform/default-locale and WebPreferences inputs for the frame's
    /// editing behavior. Neither value is derived from author document state.
    /// The embedding supplies native process-global kill-ring operations.
    /// Shared host file reader for native File controls, including session
    /// history restoration. File bytes remain lazy and outside Interaction.
    pub(crate) fn SetNativeFileReader(&self, reader: Arc<dyn fileapi::NativeFileReader>) {
        *self.state.native_file_reader.borrow_mut() = Some(reader.clone());
        if let Some(controller) = &self.form_controller {
            controller.SetFileReader(reader.clone());
        }
        if let Some(interaction) = self.state.main.popup_interaction.borrow().upgrade() {
            interaction.SetFormStateFileReader(reader.clone());
        }
        if let Some(domain) = self.state.local_frames.get() {
            for frame in domain.frames.borrow().values() {
                if let Some(runtime) = frame.runtime.borrow().as_ref() {
                    if let Some(controller) =
                        runtime.document.borrow().GetDocument().FormController()
                    {
                        controller.SetNativeFileReader(reader.clone());
                    }
                }
            }
        }
    }
    pub(crate) fn SetKillRing(
        &self,
        ring: Rc<dyn interaction::embedder::editing::KillRingPlatform>,
    ) {
        *self.state.kill_ring.borrow_mut() = Some(ring.clone());
        self.interaction
            .Bind(interaction::mutation::InteractionBinding::KillRing(ring));
    }
    pub(crate) fn SetInteractionTextSettings(
        &mut self,
        editing_behavior: interaction::embedder::editing::EditingBehaviorType,
        ui_locale: &std::ffi::CStr,
        smart_insert_delete_enabled: bool,
    ) {
        *self.state.interaction_text_settings.borrow_mut() = Some(
            interaction::embedder::hit_test::InteractionTextSettings {
                editing_behavior,
                smart_insert_delete_enabled,
                ui_locale: ui_locale.to_owned(),
            },
        );
    }
    /// Locale's native format/symbol data. DateTimeEdit behavior and retained
    /// partial values remain owned by Interaction, independent of this host.
    pub(crate) fn SetTemporalInputLocale(
        &mut self,
        locale: interaction::embedder::forms::TemporalInputLocaleData,
    ) {
        self.interaction
            .FormControlState()
            .SetTemporalInputLocale(Rc::new(locale));
    }
    /// Native widget ViewRect origin and original device scale, supplied by
    /// the host on moves, display-scale changes and visual-properties updates.
    pub(crate) fn SetContextMenuWidgetGeometry(
        &mut self,
        geometry: interaction::embedder::event_handler::NativeContextMenuWidgetGeometry,
    ) -> io::Result<()> {
        if !geometry.blink_to_dip_scale.is_finite() || geometry.blink_to_dip_scale <= 0.0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid native widget scale",
            ));
        }
        self.state.context_menu_widget_geometry.set(Some(geometry));
        Ok(())
    }

    /// Source RenderWidgetHostViewBase::SetSystemCursorSize, cc:526-530.
    /// The native host reports DIP dimensions and republishes on OS cursor
    /// settings changes; layout zoom and device scale do not alter this input.
    pub(crate) fn SetSystemCursorSize(&mut self, width_dip: f32, height_dip: f32) -> io::Result<()> {
        if !width_dip.is_finite() || !height_dip.is_finite() || width_dip < 0.0 || height_dip < 0.0
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid native cursor size",
            ));
        }
        let size = interaction::output::SizeF {
            width: width_dip,
            height: height_dip,
        };
        if self
            .state
            .native_event_handler_host
            .system_cursor_size_dip
            .get()
            != Some(size)
        {
            self.state
                .native_event_handler_host
                .system_cursor_size_dip
                .set(Some(size));
            self.cursor_hit_test = None;
            self.UpdateCursorFeedback(true);
        }
        Ok(())
    }
    /// Preserve the widget's native mouse position across document replacement.
    /// The new document resolves its hover target after it has first produced
    /// hit-test geometry, matching Blink's persistent MouseEventManager state.
    pub(crate) fn SetLastMousePosition(&mut self, position: Option<Offset>) {
        if self.cursor_position != position {
            self.cursor_position = position;
            self.hover_state_dirty = position.is_some();
            self.cursor_hit_test = None;
            self.RequestBeginFrameIfNeeded();
        }
    }
    pub fn FocusedNodeId(&self) -> Option<u64> {
        self.state.main.interaction_state.borrow().focused_element.map(dom::Element::Id)
    }
    pub(super) fn UpdateCursor(&mut self) {
        self.UpdateCursorFeedback(false);
    }
    pub(super) fn UpdateCursorFeedback(&mut self, force: bool) {
        let activities = self
            .state
            .main.layout
            .borrow_mut()
            .ScrollMut()
            .TakeNativeScrollbarActivities();
        self.interaction
            .Apply(
                interaction::mutation::InteractionMutation::NativeScrollbarActivities(activities),
                interaction::mutation::TurnScope::Document(&self.state.main.document.Handle()),
            )
            .unwrap_or_else(|error| panic!("{error}"));
        if self.state.autoscroll_cursor_overridden.get() {
            return;
        }
        // Blink LayoutView::HitTestNoLifecycleUpdate consults HitTestCache for
        // the same point and DOM version. Coalesce repeated cursor queries
        // from lifecycle and BeginFrame/Flush tails with the same proof here.
        // Pending mutations/uncertain styles cannot use an old hit result.
        let query = if !self.state.dirty.get() && self.state.MainDocument().styles_resolved.get() {
            let owner = self.state.main.document.borrow();
            let measurement_revision = owner.GetMeasurementGeometryRevision();
            let document = owner.GetDocument();
            let style = document.StyleState();
            if style.impact.IsEmpty()
                && !style.all_dirty
                && style.changes.is_empty()
                && style.dirty_style_elements.is_empty()
                && self.state.MainDocument().layout_revision.get() == Some(measurement_revision)
            {
                document
                    .CollectionMembershipKey()
                    .zip(self.frame.as_ref())
                    .map(|((owner, revision), frame)| {
                        (frame.sequence, self.cursor_position, owner, revision)
                    })
            } else {
                None
            }
        } else {
            None
        };
        // EventHandler::SelectCursor is a no-lifecycle-update hit test.  Blink
        // simply waits for the next clean lifecycle when style, Layout, or
        // fragment-local PrePaint state is not current; that transient state is
        // not a cursor failure.  Keep the synthetic hover request armed so the
        // clean BeginFrame retries against the newly presented fragment owner.
        if self.cursor_position.is_some()
            && (query.is_none()
                || self.frame.as_ref().is_none_or(|frame| {
                    PaintFragmentCursor::TryFromHandle(&frame.fragments).is_none()
                }))
        {
            self.cursor_hit_test = None;
            self.hover_state_dirty = true;
            self.RequestBeginFrameIfNeeded();
            return;
        }
        if !force && query.is_some() && query == self.cursor_hit_test {
            return;
        }
        self.cursor_hit_test = query;
        #[cfg(test)]
        {
            self.cursor_hit_test_queries += 1;
        }
        if query.is_some() {
            self.EnsureInteractionScrollOwners();
        }
        let mut image_failures = Vec::new();
        let selected = match (self.cursor_position, self.frame.as_ref()) {
            (Some(point), Some(frame)) => (|| {
                use interaction::embedder::hit_test::{
                    PreparedResidentCursorQuery, ResidentCursorError,
                };
                let screen = self
                    .state
                    .CursorScreenInfo()
                    .ok_or(ResidentCursorError::MissingHostCursorMetrics)?;
                let scroll = self
                    .state
                    .interaction_engine
                    .Scrolling()
                    .FrameScroll(self.state.MainFrameIdentity())
                    .ok_or(ResidentCursorError::MissingScrollOwner)?
                    .ScrollManager();
                let hit_testing = self.state.interaction_engine.HitTesting();
                // Source hit traversal borrows the live Layout/Paint owners.
                // Only canonical node/scrollbar identities escape this scope.
                let hit = {
                    let _document_lease = LeaseLayoutDocument(&self.state.main.document);
                    let layout = self.state.main.layout.borrow();
                    let output = layout
                        .Query().Output()
                        .ok_or(ResidentCursorError::PrePaintNotReady)?;
                    let paint = self.state.paint_engine.borrow();
                    let fragments = PaintFragmentCursor::TryFromHandle(&frame.fragments)
                        .ok_or(ResidentCursorError::PrePaintNotReady)?;
                    hit_testing.HitTestForCursor(
                        &self.state.main.document.Handle(),
                        point,
                        PreparedResidentCursorQuery {
                            layout: output,
                            fragments,
                            paint: paint.Query(),
                            paths: &paint_skia::path_hit_test::SkiaPathHitTestFactory,
                            lifecycle_clean: query.is_some(),
                            child_frames: &local_frame::LocalFrameQueries {
                                domain: self.state.local_frames.get().unwrap(),
                                paint: &paint,
                            },
                            native_paths: Arc::new(
                                paint_skia::svg_shape_path::SkiaNativePathFactory,
                            ),
                            editing_positions: Rc::new(
                                resident_editing_positions::PageResidentEditingPositions(
                                    Rc::downgrade(&self.state),
                                ),
                            ),
                        },
                    )?
                };
                hit_testing.SelectAndSetCursor(
                    &self.interaction,
                    hit,
                    &scroll,
                    screen,
                    &mut image_failures,
                )
            })(),
            _ => Ok(Some(Cursor::default())),
        };
        for failure in image_failures {
            eprintln!(
                "rechrom-cursor-image-error\t{}",
                serde_json::json!({
                    "url": self.URL(), "resource_id": failure.resource_id,
                    "kind": format!("{:?}", failure.kind), "message": failure.message,
                })
            );
        }
        let cursor = match selected {
            Ok(Some(cursor)) => cursor,
            Ok(None) => return,
            // A synchronous input default action can invalidate PrePaint after
            // the cheap lifecycle check above but before the resident layer
            // query completes. Chromium defers cursor selection until the next
            // clean lifecycle in this case; it is not a terminal query error.
            Err(interaction::embedder::hit_test::ResidentCursorError::PrePaintNotReady) => {
                self.cursor_hit_test = None;
                self.hover_state_dirty = true;
                self.RequestBeginFrameIfNeeded();
                return;
            }
            Err(error) => {
                eprintln!(
                    "rechrom-cursor-error\t{}",
                    serde_json::json!({
                        "url": self.URL(), "error": format!("{error:?}"),
                    })
                );
                return;
            }
        };
        // The embedding restores the active Page's current cursor when routing
        // changes between toolbar/content. Re-hit-testing a forced mouse move
        // must not turn an unchanged cursor value into another host event.
        self.state.interaction_engine.HitTesting().SetCursor(cursor);
    }
}

impl interaction::embedder::scroll::LocalFrameScrollHost
    for PageInteractionScrollHost
{
    fn WithLayout(&self, query: &mut dyn FnMut(&mut layout::LayoutEngine)) -> bool {
        self.owner.WithLayout(|layout| query(layout)).is_some()
    }

    fn ScrollAnimatorEnabled(&self) -> bool {
        self.owner
            .Page()
            .is_some_and(|state| state.has_begin_frame_source.get())
    }

    fn AnimationTime(&self) -> Option<CompositorTimeTicks> {
        let state = self.owner.Page()?;
        Some(state.compositor_executor.TimeTicks(std::time::Instant::now()))
    }

    fn ProgrammaticScrollAnimators(
        &self,
    ) -> Option<Rc<interaction::embedder::scroll::ProgrammaticScrollAnimatorRegistry>>
    {
        self.owner.ProgrammaticAnimators()
    }

    fn FocusedNodeId(&self) -> Option<u64> {
        self.owner.FocusedNodeId()
    }

    fn MousePressed(&self) -> bool {
        self.mouse.MousePressed()
    }

    fn BubbleLogicalScrollInParentFrame(
        &self,
        direction: interaction::embedder::scroll::ScrollDirection,
        granularity: interaction::embedder::scroll::ScrollGranularity,
    ) -> bool {
        self.owner
            .BubbleLogicalScrollInParentFrame(direction, granularity)
    }

    fn AutoscrollController(
        &self,
    ) -> Option<Rc<dyn interaction::embedder::scroll::ScrollAutoscrollController>>
    {
        self.owner.AutoscrollController()
    }

    fn KeyboardEventManager(
        &self,
    ) -> Option<Rc<dyn interaction::embedder::scroll::ScrollKeyboardEventManager>>
    {
        Some(self.keyboard.clone())
    }
}

impl interaction::embedder::event_handler::MouseFrameGeometry for PageMouseFrameGeometry {
    fn AcceptsLoadDrops(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|state| state.client.borrow().AcceptsLoadDrops())
    }
    fn LoadDroppedURL(&self, url: &str, foreground: bool, user_activation: bool) {
        let Some(state) = self.0.upgrade() else {
            return;
        };
        let origin = state
            .main.document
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
        let Some(state) = self.0.upgrade() else {
            return false;
        };
        static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let request_id = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let document_identity = state
            .main.document
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        state
            .main.directory_drop_requests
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
            state.main.directory_drop_requests.borrow_mut().remove(&target);
        }
        accepted
    }
    fn DragTargetStateChanged(&self) {
        if let Some(state) = self.0.upgrade() {
            state.InvalidateStylePreservingGeometry();
        }
    }

    fn NodeDragImage(
        &self,
        node: u64,
    ) -> io::Result<
        Option<Arc<interaction::embedder::drag::DragImageBitmap>>,
    > {
        PageMouseFrameGeometry::NodeDragImage(self, node)
    }
    fn SelectionDragOverlay(
        &self,
    ) -> io::Result<interaction::embedder::drag::DragOverlay> {
        PageMouseFrameGeometry::SelectionDragOverlay(self)
    }
    fn ResourceDragImage(
        &self,
        node: u64,
        size: (i32, i32),
    ) -> io::Result<
        Option<Arc<interaction::embedder::drag::DragImageBitmap>>,
    > {
        PageMouseFrameGeometry::ResourceDragImage(self, node, size)
    }
    fn LinkDragImage(
        &self,
        url: &str,
        label: &[u16],
    ) -> io::Result<
        Option<Arc<interaction::embedder::drag::DragImageBitmap>>,
    > {
        PageMouseFrameGeometry::LinkDragImage(self, url, label)
    }

    fn HasContentLayout(&self) -> bool {
        self.0.upgrade().is_some_and(|state| {
            state
                .main.layout
                .borrow()
                .Scroll()
                .LogicalScrollLayoutView()
                .is_some()
        })
    }
    fn DragFrameToViewport(&self, point: gfx::Point) -> Option<gfx::Point> {
        // This Page is the actual local root and its VisualViewport currently
        // has no pinch offset/scale, matching its compositor viewport metadata.
        self.HasFrameView().then_some(point)
    }

    fn AutoscrollLayoutForNode(
        &self,
        node: u64,
    ) -> Option<Rc<dyn interaction::embedder::event_handler::AutoscrollLayout>>
    {
        mouse_autoscroll::LayoutForNode(
            local_frame_scroll::InteractionScrollOwner::Root(MainDocumentPage::FromWeak(&self.0)),
            node,
        )
    }
    fn ScheduleAutoscrollAnimation(&self) {
        if let Some(state) = self.0.upgrade() {
            state.animation_begin_frame_requested.set(true);
        }
    }

    fn StartSystemDrag(
        &self,
        request: interaction::embedder::drag::SystemDragRequest,
    ) -> interaction::embedder::drag::SystemDragSupport {
        let Some(state) = self.0.upgrade() else {
            return interaction::embedder::drag::SystemDragSupport::Unsupported;
        };
        let result = state.client.borrow().StartSystemDrag(request);
        result
    }
    fn WithLayoutOutput(&self, read: &mut dyn FnMut(layout::result::LayoutOutput<'_>)) -> bool {
        let Some(state) = self.0.upgrade() else {
            return false;
        };
        state.EnsureLayoutOutput();
        let _document_lease = LeaseLayoutDocument(&state.main.document);
        let layout = state.main.layout.borrow();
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
        let state = self.0.upgrade()?;
        let layout = state.main.layout.borrow();
        let object = layout.Pointer().MouseCoordinateLayout(node)?;
        layout.Pointer().SimulatedClickRootFrameCenter(&object)
    }
    fn HasFrameView(&self) -> bool {
        self.0.upgrade().is_some_and(|state| {
            state.main.document.borrow().GetDocument().IsActive()
                && state.main.layout.borrow().Query().Output().is_some()
        })
    }

    fn LayoutZoomFactor(&self) -> Option<f32> {
        let state = self.0.upgrade()?;
        let zoom = state
            .main.layout
            .borrow()
            .Query().GetConstraints()
            .layout_zoom_factor as f32;
        Some(zoom)
    }

    fn DevicePixelRatio(&self) -> Option<f64> {
        let state = self.0.upgrade()?;
        let device_pixel_ratio = state
            .main.layout
            .borrow()
            .Query().GetConstraints()
            .device_pixel_ratio;
        Some(device_pixel_ratio)
    }

    fn LayoutViewportScrollOffset(&self) -> Option<(i32, i32)> {
        let state = self.0.upgrade()?;
        let offset = state
            .main.layout
            .borrow()
            .Pointer().MouseLayoutViewportScrollOffsetInt();
        offset
    }

    fn HasLayoutObject(&self, node_id: u64) -> bool {
        self.0.upgrade().is_some_and(|state| {
            state
                .main.layout
                .borrow()
                .EventRegistry()
                .EventRegistryLayout(Some(node_id))
                .is_some()
        })
    }

    fn IsUserScrollable(&self, node_id: u64) -> bool {
        self.0.upgrade().is_some_and(|state| {
            let _document_lease = LeaseLayoutDocument(&state.main.document);
            let engine = state.main.layout.borrow();
            let result = engine
                .Query().Output()
                .and_then(|output| output.Node(node_id))
                .is_some_and(|node| node.FocusNavigationFacts().is_user_scrollable);
            result
        })
    }

    fn IsCanvasLayoutObject(&self, node_id: u64) -> bool {
        self.0.upgrade().is_some_and(|state| {
            let _document_lease = LeaseLayoutDocument(&state.main.document);
            let engine = state.main.layout.borrow();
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
        self.HasFrameView().then_some(point)
    }

    fn RootFrameToViewport(
        &self,
        point: gfx::PointF,
    ) -> Option<gfx::PointF> {
        if !self.HasFrameView() {
            return None;
        }
        let state = self.0.upgrade()?;
        let point = state.web_view_zoom.borrow().RootFrameToViewport(point);
        Some(point)
    }

    fn NonLocatedContextMenuCoordinates(&self) -> Option<interaction::embedder::event_handler::NativeContextMenuFrameCoordinates>{
        if !self.HasFrameView() {
            return None;
        }
        let state = self.0.upgrade()?;
        let widget = state.context_menu_widget_geometry.get()?;
        let constraints = state.constraints.borrow();
        // This provider is constructed for the Page domain's actual local
        // root. Its VisualViewport currently has no pinch scale/offset, as
        // recorded by the same compositor metadata producer.
        let coordinates = interaction::embedder::event_handler::NativeContextMenuFrameCoordinates {
            visual_viewport_offset: gfx::PointF::default(),
            visual_viewport_scale: 1.0,
            visual_viewport_size: gfx::Size::new(
                (constraints.available_size.width * constraints.layout_zoom_factor).round() as i32,
                (constraints.available_size.height * constraints.layout_zoom_factor).round() as i32,
            ),
            widget_screen_origin_dip: widget.screen_origin_dip,
            blink_to_dip_scale: widget.blink_to_dip_scale,
            outermost_main_frame: true,
        };
        coordinates.IsValid().then_some(coordinates)
    }
    fn NonLocatedRectFromRootFrame(
        &self,
        rect: gfx::Rect,
    ) -> Option<gfx::Rect> {
        // LocalFrameView::ConvertFromRootFrame's ParentFrameView()==nullptr
        // branch. Child frame views are separate LocalFrame owners and never
        // use this Page-local-root provider.
        self.HasFrameView().then_some(rect)
    }
    fn NonLocatedPointToRootFrame(
        &self,
        point: gfx::Point,
    ) -> Option<gfx::Point> {
        self.HasFrameView().then_some(point)
    }
    fn NonLocatedRectToRootFrame(
        &self,
        rect: gfx::Rect,
    ) -> Option<gfx::Rect> {
        self.HasFrameView().then_some(rect)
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
