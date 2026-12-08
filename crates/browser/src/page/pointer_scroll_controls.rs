//! The scrollbar and resizer mutations whose routing the Page owns: the
//! overlay-fade timer bookkeeping on the frame's Document, the composited
//! scrollbar layer's Mac animation values and the resize's inline-style DOM
//! mutation. Every read and the clock / timer / gesture services are
//! Interaction's (FrameView, FrameScheduler).
use super::*;
use foundation::{ Persistent};
use interaction::{
    embedder::scroll::{PagePointerScrollControls, ScrollbarTimerKind},
    mutation::ScrollbarTimerTask,
};
use layout::mutation::{LayoutMutation, PointerMutation};
use layout::{object::Scrollbar, queries::NativePointerResizeArea};
impl PageState {
    /// The scrollbar has no resident composited PaintedScrollbarLayer:
    /// Blink's ordinary targeted scrollbar paint invalidation, in the owning
    /// frame, then the pending compositor scroll offsets of that main frame.
    fn InvalidateCompositedScrollbarPaint(&self, element: foundation::CompositorElementId) {
        let frames = self.FrameTree();
        let requested_main_frame = frames.InvalidateCompositorScrollbarElement(element) || {
            let target = {
                let lease_main = self.MainDocument();
                let _document_lease = super::LeaseLayoutDocument(&lease_main.document);
                let target = self.MainDocument().layout.borrow().Query().CompositorScrollbarOwner(element);
                target
            };
            let invalidated = target
                .is_some_and(|target| self.MainDocument().document.borrow_mut().InvalidatePaintForNode(target));
            if invalidated {
                self.ScheduleFrame();
            }
            invalidated
        };
        if requested_main_frame {
            frames.CommitCompositorScrollOffsets();
        }
    }
}
/// ScrollableArea::fade_overlay_scrollbars_timer_: one pending overlay fade
/// per scrollable area, keyed by the area's identity.
pub(crate) struct OverlayTimer {
    generation: u64,
    token: dom_values::popup_types::PopupTaskId,
    area: NativePointerResizeArea,
    /// The frame whose controls posted the fade; the entry ends with it.
    frame: Weak<super::local_frame::LocalFrame>,
}
// The fade timers live with their scrollable areas (Blink keeps the timer on
// the ScrollableArea), which belong to the frame's Document: they are held by
// the FrameDocument (overlay_scrollbar_timers), not by the frame's client.

/// The frame's owners for one pointer-control call.
fn PointerState(client: &FrameClient) -> PointerFrameState {
    // A child's owners resolve only while its Document is the frame's
    // current one.
    let owners = client.BoundOwners().expect("pointer runtime was retired");
    let identity = owners.frame.state.Identity();
    let child = (!owners.is_main).then(|| (owners.frame.clone(), owners.document.clone()));
    PointerFrameState {
        page: owners.page,
        doc: owners.document,
        identity,
        child,
    }
}

/// The Page task a frame's scrollbar timer runs as.
pub(super) fn TimerTask(
    client: &FrameClient,
    task: ScrollbarTimerTask,
) -> super::popup_tasks::PageInteractionTask {
    // The main frame's scrollbar timers are the Page's own task; a child's
    // carry its frame identity and generation.
    if client.IsMainFrame() {
        super::popup_tasks::PageInteractionTask::Scrollbar(task)
    } else {
        let frame = client.Frame().expect("retained pointer Frame");
        super::popup_tasks::PageInteractionTask::ChildScrollbar {
            frame: frame.state.Identity(),
            generation: frame.generation.get(),
            task,
        }
    }
}

impl PagePointerScrollControls for FrameClient {
    fn ScrollbarInteraction(
        &self,
        owner: &Persistent<Scrollbar>,
        event: layout::values::NativeScrollbarInteraction,
    ) -> io::Result<()> {
        let state = PointerState(self);
        // A Browser Page is an ordinary LocalFrame, including browser chrome.
        // It is not Blink's separate PagePopup widget.
        let update = state.Layout().borrow().Pointer().PointerScrollbarInteraction(
            unsafe { &*owner.Get() },
            event,
            false,
        );
        let Some((area, update)) = update else {
            return Ok(());
        };
        let identity = area.Identity();
        if update.stop_timer || update.schedule_after_us.is_some() {
            let timer = self
                .Document()
                .and_then(|document| document.overlay_scrollbar_timers.borrow_mut().remove(&identity));
            if let Some(timer) = timer {
                state.page.popup_tasks.Cancel(timer.token);
            }
        }
        if let Some(delay) = update.schedule_after_us {
            let Some(timers_owner) = self.Document() else {
                return Ok(());
            };
            let generation = timers_owner
                .overlay_scrollbar_generation
                .get()
                .checked_add(1)
                .expect("overlay timer generation");
            timers_owner.overlay_scrollbar_generation.set(generation);
            let document = state.page.MainDocument().document.borrow().GetDocument().RootHandle();
            let token = state.page.popup_tasks.Post(
                document,
                delay as f64 / 1_000_000.,
                TimerTask(self, ScrollbarTimerTask {
                    scrollbar_identity: identity,
                    generation,
                    kind: ScrollbarTimerKind::OverlayFade,
                }),
            );
            timers_owner.overlay_scrollbar_timers.borrow_mut().insert(
                identity,
                OverlayTimer {
                    generation,
                    token,
                    area,
                    frame: self.frame.clone(),
                },
            );
        }
        state.page.ScheduleFrame();
        Ok(())
    }
    fn RunOverlayFadeTimer(&self, task: ScrollbarTimerTask) {
        let Some(timers_owner) = self.Document() else {
            return;
        };
        // Only the fade this task was posted for (a newer one replaced it).
        let timer = {
            let mut timers = timers_owner.overlay_scrollbar_timers.borrow_mut();
            if !timers
                .get(&task.scrollbar_identity)
                .is_some_and(|timer| timer.generation == task.generation)
            {
                return;
            }
            timers
                .remove(&task.scrollbar_identity)
                .expect("live overlay task")
        };
        let state = PointerState(self);
        state.Layout().borrow_mut().Apply(state.Document().borrow().GetDocument(), LayoutMutation::Pointer(
            PointerMutation::ScrollbarFadeTimerFired(&timer.area),
        ));
        state.page.ScheduleFrame();
    }
    fn PublishMacScrollbarAnimation(
        &self,
        owner: &Persistent<Scrollbar>,
        thumb: f32,
        track: f32,
        width: i32,
        thumb_dirty: bool,
        track_dirty: bool,
        hidden: Option<bool>,
    ) {
        let state = PointerState(self);
        let update = {
            let layout = state.Layout().borrow();
            layout.Pointer().PublishPointerMacScrollbarAnimation(
                unsafe { &*owner.Get() },
                thumb,
                track,
                width,
                thumb_dirty,
                track_dirty,
                hidden,
            )
        };
        if let Some(update) = update {
            // The composited scrollbar layer takes the values in this task
            // (S1b-8d); without one, Blink's targeted scrollbar paint
            // invalidation runs instead.
            if !state.page.ApplyScrollbarPaint(
                compositor_values::input_types::ElementId::new(
                    update.compositor_element_id.GetInternalValue(),
                ),
                update.painted_opacity,
                update.painted_thumb_width,
                update.needs_repaint,
            ) {
                state.page.InvalidateCompositedScrollbarPaint(foundation::CompositorElementId::new(
                    update.compositor_element_id.GetInternalValue(),
                ));
            }
            // Scrollbar visibility lives in the scroll property tree rather
            // than the painted layer snapshot. Admit only its native owner to
            // Paint; ordinary opacity/width animation stays compositor-direct.
            if update.hidden_changed {
                state.InvalidatePaintForNode(update.target_node_id);
            }
            state.page.ScheduleFrame();
        }
    }
    fn Resize(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
        transform: &gfx::Transform,
    ) -> io::Result<()> {
        let state = PointerState(self);
        let plan =
            state
                .Layout()
                .borrow()
                .Pointer().PlanPointerResize(area, state.PointFromRoot(point), transform);
        let Some(plan) = plan else {
            return Ok(());
        };
        // Source Element::SetInlineStyleProperty owns declaration mutation.
        // Native Layout supplies only typed pixel values, never CSS text.
        for (property, value) in [
            (style_values::CSSPropertyID::kWidth, plan.width_px),
            (style_values::CSSPropertyID::kHeight, plan.height_px),
        ] {
            let Some(value) = value else {
                continue;
            };
            let result = {
                let owner = state.Document().borrow();
                let document = owner.GetDocument();
                let index = document.FindNodeById(plan.node_id).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "resize element detached")
                })?;
                let value = style::css_values::numeric(
                    value as f64,
                    style::css_primitive_value::UnitType::kPixels,
                );
                style::SetInlineCSSPropertyValue(
                    &document.Node(index).InlineStyle(),
                    property,
                    value,
                    document.GetCompatibilityMode()
                        == dom::persistent_document::CompatibilityMode::kNoQuirks,
                )
            };
            let (inline_style, independent) = match result {
                style::CSSInlineDeclarationMutation::Changed(value) => (value, false),
                style::CSSInlineDeclarationMutation::ChangedIndependent(value) => (value, true),
                style::CSSInlineDeclarationMutation::Unchanged => continue,
            };
            state.ApplyDOMMutation(dom::dom_mutation::DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: plan.node_id,
                name: "style".into(),
                value: inline_style.SourceText().to_owned(),
                inline_style: Some(inline_style),
                inline_style_independent: independent,
                ..Default::default()
            });
        }
        // Source cc:2513 Document::UpdateStyleAndLayout(kSizeChange). All
        // Layout borrows above ended before publishing DOM changes or flushing.
        state.EnsureLayoutOutput();
        Ok(())
    }
}

/// The original per-Document owners, borrowed through one pointer-control
/// provider. Shared host timing/task services stay on the containing Page.
struct PointerFrameState {
    /// The frame's Page (Frame::GetPage): task runner, timing, compositor.
    page: Rc<PageState>,
    /// The frame's Document and per-document engines.
    doc: Rc<FrameDocument>,
    /// The frame's identity in the frame tree.
    identity: u64,
    /// The child frame's owners; None for the main frame.
    child: Option<(
        Rc<super::local_frame::LocalFrame>,
        Rc<FrameDocument>,
    )>,
}
impl PointerFrameState {
    fn Layout(&self) -> &RefCell<layout::LayoutEngine> {
        &self.doc.layout
    }
    fn Document(&self) -> &Rc<DocumentEngine> {
        &self.doc.document
    }
    /// LocalFrameView::ConvertFromRootFrame for the frame's view (identity
    /// for the main frame).
    fn PointFromRoot(&self, point: gfx::Point) -> gfx::Point {
        self.page
            .FrameTree()
            .RootPointToFrame(self.identity, point)
            .expect("prepared embedded owner coordinates")
    }
    fn EnsureLayoutOutput(&self) {
        // Document::UpdateStyleAndLayout for the frame's Document, its
        // ancestors' first.
        self.page.UpdateStyleAndLayoutForFrameOrFail(self.identity);
    }
    // The main frame's DOM mutations go through the Page's mutation path
    // (mutation observers, animation paint batch); a child's apply on its
    // DocumentEngine and dirty the frame tree.
    fn ApplyDOMMutation(&self, mutation: dom::dom_mutation::DOMMutation) {
        if let Some((frame, runtime)) = &self.child {
            runtime
                .document
                .ApplyDOMMutation(&mutation)
                .unwrap_or_else(|error| std::panic::panic_any(error));
            frame.ScheduleVisualUpdate();
        } else {
            self.page.ApplyDOMMutationWithoutScript(&mutation);
        }
    }
    fn InvalidatePaintForNode(&self, node: u64) {
        if self.Document().borrow_mut().InvalidatePaintForNode(node) {
            if let Some((frame, _)) = &self.child {
                frame.ScheduleVisualUpdate();
            } else {
                self.page.ScheduleFrame();
            }
        }
    }
}
