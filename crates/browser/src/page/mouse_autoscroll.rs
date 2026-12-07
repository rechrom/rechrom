//! Embedding effects for the single EventHandler AutoscrollController.
use super::*;
use interaction::embedder::event_handler::AutoscrollHostEffect;
use interaction::embedder::event_handler::AutoscrollStopServices;

pub(super) struct PageAutoscrollStop(pub(super) Weak<PageState>);
impl AutoscrollStopServices for PageAutoscrollStop {
    // WebFrameWidgetImpl.cc:4549-4566. Performance belongs to this Window;
    // the input host receives the same document's ordered routing effect.
    fn NotifyAutoscrollForSelectionInMainFrame(&self, active: bool) {
        let Some(state) = self.0.upgrade() else {
            return;
        };
        state
            .client
            .borrow_mut()
            .DidAutoscroll(AutoscrollHostEffect::AutoscrollSelectionActive(active));
        if !active {
            if let Some(performance) = state.window_performance_timing.ExistingEventTimingSource() {
                performance.ResetAutoscroll();
            }
        }
    }
    fn SystemAutoscrollEnd(&self) {
        if let Some(state) = self.0.upgrade() {
            state
                .client
                .borrow_mut()
                .DidAutoscroll(AutoscrollHostEffect::AutoscrollEnd);
        }
    }
    fn SetCursorOverridden(&self, overridden: bool) {
        if let Some(state) = self.0.upgrade() {
            state.autoscroll_cursor_overridden.set(overridden);
        }
    }
    fn UpdateCursor(&self) {
        if let Some(state) = self.0.upgrade() {
            // Consumed by Page's existing post-input/lifecycle cursor refresh.
            state.scroll_finished_hover_dirty.set(true);
        }
    }
}

use super::local_frame_scroll::InteractionScrollOwner;
use interaction::embedder::event_handler::AutoscrollLayout;
use interaction::input_events::web::PointF;
use layout::queries::{NativeAutoscrollLayout, NativeAutoscrollSource};

/// Roots the original LayoutObject. All geometry and scrolling enters the
/// owning LayoutEngine for one call, exactly like the logical-scroll adapter.
struct PageAutoscrollLayout {
    owner: InteractionScrollOwner,
    native: NativeAutoscrollLayout,
}
impl PageAutoscrollLayout {
    fn Wrap(&self, native: NativeAutoscrollLayout) -> Rc<dyn AutoscrollLayout> {
        Rc::new(Self {
            owner: self.owner.clone(),
            native,
        })
    }
    fn Query<T>(&self, query: impl FnOnce(&NativeAutoscrollSource<'_>) -> T) -> Option<T> {
        self.owner.WithLayout(|engine| {
            let scroll = engine.Pointer().MouseLayoutViewportScrollOffset().unwrap_or_default();
            let frame = layout::values::NativeScrollFrameGeometry {
                document_to_root_frame: Offset {
                    x: -(scroll.0 as f64),
                    y: -(scroll.1 as f64),
                },
            };
            let source = engine.ScrollMut().NativeAutoscrollSource(&self.native, frame)?;
            Some(query(&source))
        })?
    }
    fn Document(&self) -> Option<Rc<DocumentEngine>> {
        Some(self.owner.Doc()?.document.clone())
    }
    fn LocalFramePoint(&self, p: (f64, f64)) -> Option<(f64, f64)> {
        if let Some((frame, _)) = self.owner.ChildOwners() {
            let point = frame.domain.upgrade()?.RootPointToFrameFloat(
                frame.state.Identity(),
                gfx::PointF::new(p.0 as f32, p.1 as f32),
            )?;
            Some((point.x() as f64, point.y() as f64))
        } else {
            Some(p)
        }
    }
    fn OwnerLayoutInParentFrame(&self) -> Option<Rc<dyn AutoscrollLayout>> {
        let (frame, _) = self.owner.ChildOwners()?;
        let domain = frame.domain.upgrade()?;
        let node = frame.state.Owner()?.Id();
        LayoutForNode(domain.ScrollOwner(frame.parent)?, node)
    }
}
/// The node's LayoutObject in `owner`'s frame (a child frame's only while
/// its runtime is current).
pub(super) fn LayoutForNode(
    owner: InteractionScrollOwner,
    node: u64,
) -> Option<Rc<dyn AutoscrollLayout>> {
    let doc = owner.Doc()?;
    let native = doc.layout.borrow().Scroll().AutoscrollLayoutFor(node)?;
    Some(Rc::new(PageAutoscrollLayout { owner, native }))
}
impl InteractionScrollOwner {
    /// Route Layout's ScrollRectToVisible result to the frame's owners. The
    /// main frame also enqueues each moved scroller's scroll event
    /// (PageState::ApplyNativeScrollResult); a child applies its programmatic
    /// requests and paint invalidation (LocalFrame::ApplyNativeScrollResult).
    pub(super) fn ApplyNativeScrollResult(&self, result: layout::values::NativeScrollResult) {
        match self {
            InteractionScrollOwner::Root(page) => {
                if let Some(page) = page.upgrade() {
                    page.ApplyNativeScrollResult(result);
                }
            }
            InteractionScrollOwner::Child { .. } => {
                if let Some((frame, runtime)) = self.ChildOwners() {
                    frame.ApplyNativeScrollResult(&runtime, result);
                }
            }
        }
    }
}
impl AutoscrollLayout for PageAutoscrollLayout {
    fn Identity(&self) -> usize {
        self.native.Identity()
    }
    // LayoutObject::GetFrame(): the frame of the object's Document, read
    // from the owner without entering Layout, because StopAutoscrollIfNeeded
    // asks it from inside the destroying Layout mutation
    // (layout_object.cc:4086-4091).
    fn FrameIdentity(&self) -> Option<usize> {
        match &self.owner {
            InteractionScrollOwner::Root(page) => {
                (page.strong_count() != 0).then(|| page.as_ptr() as usize)
            }
            InteractionScrollOwner::Child { .. } => self
                .owner
                .ChildOwners()
                .map(|(frame, _)| Rc::as_ptr(&frame) as usize),
        }
    }
    fn HasPage(&self) -> bool {
        self.Document()
            .is_some_and(|document| document.borrow().GetDocument().IsActive())
    }
    fn IsBox(&self) -> bool {
        self.Query(|s| s.IsBox()).unwrap_or(false)
    }
    fn HasNode(&self) -> bool {
        self.Query(|s| s.NodeId().is_some()).unwrap_or(false)
    }
    fn NodeId(&self) -> Option<u64> {
        self.Query(|s| s.NodeId()).flatten()
    }
    // GetFrame()->IsAttached() && IsOutermostMainFrame()
    // (autoscroll_controller.cc:523-535): the root frame stays attached
    // while its Page lives, through its Document's Shutdown (frame.cc
    // Detach advances to kDetached last), so this reads no Document or
    // Layout owner.
    fn IsAttachedOutermostMainFrame(&self) -> bool {
        matches!(&self.owner, InteractionScrollOwner::Root(page) if page.strong_count() != 0)
    }
    fn FindAutoscrollable(&self, middle: bool) -> Option<Rc<dyn AutoscrollLayout>> {
        use layout::values::NativeAutoscrollSearch;
        match self.Query(|source| source.FindAutoscrollableInFrame(middle))? {
            NativeAutoscrollSearch::Found(layout) => Some(self.Wrap(layout)),
            NativeAutoscrollSearch::ParentFrame => {
                self.OwnerLayoutInParentFrame()?.FindAutoscrollable(middle)
            }
            NativeAutoscrollSearch::NotFound => None,
        }
    }
    fn NodeAutoscrollBox(&self) -> Option<Rc<dyn AutoscrollLayout>> {
        let document = self.Document()?;
        let node = self.Query(|s| s.NodeId())??;
        let owner = document.borrow();
        let d = owner.GetDocument();
        let i = d.FindNodeById(node)?;
        // Node's default is null; HTMLSelectElement.cc:1371-1373 is the only
        // desktop override, returning its own box only for listbox selects.
        if !d.Node(i).IsHTMLElement("select") || d.SelectUsesMenuList(i) {
            return None;
        }
        drop(owner);
        self.Query(|s| s.IsBox())
            .unwrap_or(false)
            .then(|| self.Wrap(self.native.clone()))
    }
    fn StopNodeAutoscroll(&self) {
        // Ordinary Node::StopAutoscroll is empty. Select's source release is
        // executed by the call-scoped interaction transaction, never retained
        // as a dispatcher callback on Page.
    }
    fn CalculateAutoscrollDirection(&self, p: PointF) -> (f64, f64) {
        if let Some((frame, runtime)) = self.owner.ChildOwners() {
            let Some(mut rect) = self.Query(|source| source.ScrollingBoxRect()).flatten() else {
                return (0.0, 0.0);
            };
            let scroll = runtime
                .doc.layout
                .borrow()
                .Pointer().MouseLayoutViewportScrollOffset()
                .unwrap_or_default();
            rect = gfx::RectF::new(
                gfx::PointF::new(rect.x() - scroll.0, rect.y() - scroll.1),
                rect.size(),
            );
            let Some(domain) = frame.domain.upgrade() else {
                return (0.0, 0.0);
            };
            let rect = domain.MapChildRect(&frame, rect);
            return self
                .Query(|source| {
                    source
                        .CalculateAutoscrollDirectionForRootRect((p.x() as f64, p.y() as f64), rect)
                })
                .unwrap_or_default();
        }
        self.Query(|s| s.CalculateAutoscrollDirection((p.x() as f64, p.y() as f64)))
            .unwrap_or_default()
    }
    fn Autoscroll(&self, p: (f64, f64)) -> bool {
        let Some(p) = self.LocalFramePoint(p) else {
            return false;
        };
        let Some(result) = self.Query(|s| s.Autoscroll(p)) else {
            return false;
        };
        let did_scroll = result.did_scroll;
        self.owner.ApplyNativeScrollResult(result);
        did_scroll
    }
    fn ParentCrossingDocumentBoundary(&self) -> Option<Rc<dyn AutoscrollLayout>> {
        if let Some(parent) = self.Query(|s| s.Parent())? {
            return Some(self.Wrap(parent));
        }
        self.OwnerLayoutInParentFrame()
    }
    fn HasScrollableOverflow(&self, horizontal: bool) -> bool {
        self.Query(|s| s.HasScrollableOverflow(horizontal))
            .unwrap_or(false)
    }
    fn CanPropagate(&self, horizontal: bool) -> bool {
        self.Query(|s| {
            let (x, y, bx, by) = s.PropagationFacts();
            if horizontal {
                !x || bx == style_values::style_constants::EOverscrollBehavior::kAuto
            } else {
                !y || by == style_values::style_constants::EOverscrollBehavior::kAuto
            }
        })
        .unwrap_or(false)
    }
    fn IsUserScrollable(&self) -> bool {
        self.Query(|s| s.IsUserScrollable()).unwrap_or(false)
    }
}

impl local_frame::LocalFrameDomain {
    /// The per-frame owner handle of frame `token`, the main frame included;
    /// a child's names its current runtime.
    pub(super) fn ScrollOwner(&self, token: u64) -> Option<InteractionScrollOwner> {
        if token == self.root {
            return Some(InteractionScrollOwner::Root(self.page.Downgrade()));
        }
        let frame = self.Frame(token)?;
        let runtime = frame.runtime.borrow().clone()?;
        Some(InteractionScrollOwner::Child {
            frame: Rc::downgrade(&frame),
            runtime: Rc::downgrade(&runtime),
        })
    }
    pub(super) fn AnimateChildAutoscroll(&self, frame_time: std::time::Instant) -> io::Result<()> {
        let Some(page) = self.page.upgrade() else {
            return Ok(());
        };
        let time = page.compositor_executor.TimeTicks(frame_time);
        let time = interaction::events::TimeTicks::FromInternalValue(
            time.since_origin().InMicroseconds(),
        );
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            let Some(engine) = self.FocusInteraction(frame.state.Identity()) else {
                continue;
            };
            // The Page's AutoscrollController animates in the frame of its
            // autoscrolling LayoutObject only.
            let active = engine
                .PageInputControllers()
                .autoscroll_services
                .borrow()
                .as_ref()
                .is_some_and(|owner| owner.NeedsAnimationInFrame(Rc::as_ptr(&frame) as usize));
            if !active || !frame.IsCurrentRuntime(&runtime) {
                continue;
            }
            let window = frame
                .navigation
                .borrow()
                .window
                .clone()
                .filter(|window| Rc::ptr_eq(&window.document, &runtime.doc.document));
            if let Some(window) = window {
                let mut result = Ok(());
                window.executor.WithRuntimeAndRealm(&mut |script, realm| {
                    let script = RefCell::new(script);
                    let listeners = Rc::new(|invocation: &EventListenerInvocation<'_>, document: &interaction::mutation::InteractionDocument, _: &interaction::output::InteractionDOMMutationEmitter| {
                        window.interaction.DispatchListeners(document, invocation, &mut **script.borrow_mut(), realm, &mut |error| page.client.borrow_mut().DidReportScriptError(error))
                    });
                    let scoped = engine.WithScopedListeners(listeners);
                    result = scoped
                        .Apply(
                            interaction::mutation::InteractionMutation::SelectionAutoscroll(time),
                            interaction::mutation::TurnScope::Document(&runtime.doc.document.Handle()),
                        )
                        .map(|_| ())
                        .map_err(|error| error.to_string());
                    window.interaction.CompleteFormSubmissions(&scoped);
                });
                result.map_err(io::Error::other)?;
            } else {
                engine
                    .Apply(
                        interaction::mutation::InteractionMutation::SelectionAutoscroll(time),
                        interaction::mutation::TurnScope::Document(&runtime.doc.document.Handle()),
                    )
                    .map_err(|error| io::Error::other(error.to_string()))?;
                runtime.CompleteNoScriptFormSubmissions(&frame, &engine);
            }
        }
        Ok(())
    }
}
