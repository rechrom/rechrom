// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:72-1524.
//! Flat positions live only inside a frame read. Resolve event targets,
//! markers and focus before layout can reenter the event handler.
use super::{EventTargetRef, FrameMouseSelection, TextGranularity, H, P, S};
use interaction_editing_core::core::editing::{
    bidi_adjustment,
    editing_position_context::{DomSelection, EditingPositionContext, FlatSelection},
    markers::document_marker_controller::MarkerTypes,
    position::{Position, PositionTree, PositionWithAffinity, TextAffinity},
    position_iterator::PositionIterator,
    selection_adjuster::{self, WordInclusion},
    selection_hit_test, visible_navigation, visible_selection,
    visible_units::EditingBoundaryCrossingRule as Rule,
};
use layout::values::{
    DOMSelection, EditingPositionOptions, EditingPositionWithAffinity, EditingTextAffinity,
};
use std::cell::RefCell;

fn Native(
    ctx: &EditingPositionContext<'_>,
    position: Position<u64>,
    affinity: TextAffinity,
) -> Option<EditingPositionWithAffinity> {
    ctx.NativeCaretPosition(&PositionWithAffinity { position, affinity })
}

impl<'scope> FrameMouseSelection<'scope> {
    fn ReadGeometry<T>(&self, read: impl FnOnce(&EditingPositionContext<'_>) -> T) -> Option<T> {
        let locale = self.positions.Locale()?;
        let frame = self.positions.frame;
        let result = frame.WithFlatPositions(locale, read);
        if result.is_none() {
            self.Fault("SelectionController native mouse geometry");
        }
        result
    }

    fn ReadPosition(
        &self,
        read: impl FnOnce(&EditingPositionContext<'_>) -> Option<EditingPositionWithAffinity>,
    ) -> Option<P> {
        self.positions.Position(self.ReadGeometry(read)??)
    }
    pub fn RootEditableHasChildren(&self, n: &EventTargetRef) -> Option<bool> {
        let node = self.positions.NodeId(n)?;
        self.ReadGeometry(|ctx| {
            let p = Position::FirstPositionInOrBeforeNode(ctx, &node);
            let root = ctx.RootEditableElementOf(&p)?;
            Some(ctx.Dom().ChildCount(&root) > 0)
        })?
    }

    pub fn IsUserNodeDraggable(&self, h: &H) -> bool {
        h.InnerNode()
            .and_then(|n| self.ReadGeometry(|ctx| ctx.NodeIsDraggable(n.Id())))
            .unwrap_or(false)
    }
    pub fn HitTestResultIsMisspelled(&self, h: &H, page_default: bool) -> bool {
        let Some(p) = self.positions.PositionOfHit(h, false) else {
            return false;
        };
        let focused = self
            .positions
            .dispatch
            .KeyboardState()
            .borrow()
            .focused_element
            .map(dom::Element::Id);

        let owner = self.MarkerOwner();
        self.ReadGeometry(|ctx| {
            let dom = ctx.Dom();
            selection_hit_test::HitTestResultIsMisspelled(
                &dom,
                focused,
                ctx,
                owner.SourceController(),
                &dom.SourceCaretPosition(p.value).position,
                page_default,
            )
        })
        .unwrap_or(false)
    }
    pub fn SpellCheckMarkerGroupAtPosition(&self, p: &P) -> Option<(P, P)> {
        let owner = self.MarkerOwner();
        let (a, b) = self.ReadGeometry(|ctx| {
            let group = owner.SourceController().FirstMarkerGroupAroundPosition(
                ctx,
                &ctx.SourceCaretPosition(p.value).position,
                MarkerTypes::Misspelling(),
            )?;
            let dom = ctx.Dom();
            let (a, b) = group.Bounds(&dom)?;
            Some((
                Native(&dom, a, TextAffinity::Downstream)?,
                Native(&dom, b, TextAffinity::Downstream)?,
            ))
        })??;
        Some((self.positions.Position(a)?, self.positions.Position(b)?))
    }
    pub fn AnnotationAtHit(&self, h: &H) -> Option<selection_hit_test::MarkerAnnotationType> {
        h.InnerNode()?;
        h.InnerNodeFrame()?;
        let p = self.positions.PositionOfHit(h, false)?;
        let owner = self.MarkerOwner();
        self.ReadGeometry(|ctx| {
            let dom = ctx.Dom();
            selection_hit_test::AnnotationAtHitPosition(
                &dom,
                ctx,
                owner.SourceController(),
                true,
                true,
                &dom.SourceCaretPosition(p.value).position,
            )
        })?
    }
    pub fn ParentAnchoredPosition(&self, p: &P) -> Option<P> {
        self.ReadPosition(|ctx| {
            let p = ctx.SourceCaretPosition(p.value);
            Native(ctx, p.position.ParentAnchoredEquivalent(ctx), p.affinity)
        })
    }
    pub fn PositionRespectingEditingBoundary(&self, h: &H) -> Option<P> {
        let selection = self.CurrentVisible();
        let focus = selection.Focus()?;
        let hit = self.positions.PositionOfHit(h, false)?;
        let behavior = self.positions.settings.as_ref()?.editing_behavior;

        let target = h.InnerNode()?.Id();
        let point = *h.LocalPoint();
        let options = EditingPositionOptions {
            move_caret_to_horizontal_boundary_when_past_top_or_bottom: behavior
                .ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(),
            ..Default::default()
        };
        self.ReadPosition(|ctx| {
            ctx.PositionRespectingEditingBoundary(
                focus.value.position,
                target,
                hit.value,
                point,
                options,
            )
        })
    }
    pub fn SelectionHasFocus(&self) -> bool {
        self.positions.frame.PrepareEditing();
        let focused = self
            .positions
            .dispatch
            .KeyboardState()
            .borrow()
            .focused_element
            .map(dom::Element::Id);

        let selection = self.positions.frame.Current();
        self.ReadGeometry(|ctx| ctx.SelectionHasFocus(selection, focused))
            .unwrap_or(false)
    }
    pub fn PositionIsEquivalent(&self, a: &P, b: &P) -> bool {
        self.ReadGeometry(|ctx| {
            let a = ctx.SourceCaretPosition(a.value);
            let b = ctx.SourceCaretPosition(b.value);
            a.position.IsEquivalent(ctx, &b.position)
        })
        .unwrap_or(false)
    }
    pub fn ExpandWithGranularity(&self, s: &S, g: TextGranularity) -> S {
        let expanded = s.value.and_then(|selection| {
            self.ReadGeometry(|ctx| {
                let (a, f, affinity) = FlatSelection(ctx, selection);
                DomSelection(
                    ctx,
                    visible_selection::ComputeVisibleSelectionInFlatTree(
                        ctx,
                        &a,
                        &f,
                        affinity,
                        g,
                        WordInclusion::Default,
                    ),
                )
            })?
        });
        self.positions.Selection(expanded)
    }
    pub fn EnclosingBlock(&self, n: &EventTargetRef) -> Option<EventTargetRef> {
        let node = self.positions.NodeId(n)?;
        let block = self.ReadGeometry(|ctx| {
            ctx.EnclosingBlock(
                &Position::FirstPositionInOrBeforeNode(ctx, &node),
                Rule::CanCross,
            )
        })??;
        self.positions.targets.ResolveTarget(block)
    }
    pub fn FirstPositionInNode(&self, n: &EventTargetRef) -> P {
        let id = self.positions.NodeId(n).expect("live source node");
        self.ReadPosition(|ctx| {
            Native(
                ctx,
                Position::FirstPositionInNode(id),
                TextAffinity::Downstream,
            )
        })
        .expect("source node has first position")
    }
    pub fn LastPositionInNode(&self, n: &EventTargetRef) -> P {
        let id = self.positions.NodeId(n).expect("live source node");
        self.ReadPosition(|ctx| {
            Native(
                ctx,
                Position::LastPositionInNode(ctx, &id),
                TextAffinity::Downstream,
            )
        })
        .expect("source node has last position")
    }
    pub fn StartRespectingGranularity(&self, p: &P, g: TextGranularity) -> Option<P> {
        self.ReadPosition(|ctx| {
            let p = ctx.SourceCaretPosition(p.value);
            Native(
                ctx,
                selection_adjuster::ComputeStartRespectingGranularity(
                    ctx,
                    &p,
                    g,
                    WordInclusion::Default,
                ),
                p.affinity,
            )
        })
    }
    pub fn EndRespectingGranularity(&self, start: &P, p: &P, g: TextGranularity) -> Option<P> {
        self.ReadPosition(|ctx| {
            let start = ctx.SourceCaretPosition(start.value);
            let p = ctx.SourceCaretPosition(p.value);
            Native(
                ctx,
                selection_adjuster::ComputeEndRespectingGranularity(
                    ctx,
                    &start.position,
                    &p,
                    g,
                    WordInclusion::Default,
                ),
                p.affinity,
            )
        })
    }
    pub fn PreviousPosition(&self, p: &P) -> Option<P> {
        self.ReadPosition(|ctx| {
            let p = ctx.SourceCaretPosition(p.value);
            let previous = visible_navigation::PreviousPositionOf(ctx, &p.position, Rule::CanCross);
            ctx.NativeCaretPosition(previous.ToPositionWithAffinity())
        })
    }
    pub fn AdjustAtBidiBoundary(&self, a: &P, b: &P) -> S {
        let selection = self.ReadGeometry(|ctx| {
            let (a, b) = bidi_adjustment::AdjustForRangeSelection(
                ctx,
                &ctx.SourceCaretPosition(a.value),
                &ctx.SourceCaretPosition(b.value),
            );
            Some(DOMSelection {
                anchor: Native(ctx, a, TextAffinity::Downstream)?.position,
                focus: Native(ctx, b, TextAffinity::Downstream)?.position,
                affinity: EditingTextAffinity::Downstream,
            })
        });
        if matches!(selection, Some(None)) {
            self.Fault("SelectionController native mouse geometry");
        }
        self.positions.Selection(selection.flatten())
    }
    pub fn PositionIterator(&self, p: &P) -> MousePositionIterator<'_, 'scope> {
        let state = self.ReadGeometry(|ctx| {
            MouseSelectionCursor::new(
                ctx,
                PositionIterator::new(ctx, &ctx.SourceCaretPosition(p.value).position),
            )
        });
        MousePositionIterator {
            owner: self,
            state: RefCell::new(state),
            fallback: p.clone(),
        }
    }
}

struct MouseSelectionCursor {
    iterator: PositionIterator<u64>,
    position: Option<EditingPositionWithAffinity>,
    node: Option<u64>,
    at_start: bool,
    at_end: bool,
}
impl MouseSelectionCursor {
    fn new(ctx: &EditingPositionContext<'_>, iterator: PositionIterator<u64>) -> Self {
        Self {
            position: Native(ctx, iterator.ComputePosition(ctx), TextAffinity::Downstream),
            node: iterator.GetNode().copied(),
            at_start: iterator.AtStart(ctx),
            at_end: iterator.AtEnd(ctx),
            iterator,
        }
    }
}
/// PositionIteratorAlgorithm<EditingInFlatTreeStrategy> (position_iterator.h)
/// over the frame's resident position cursor.
pub struct MousePositionIterator<'a, 'scope> {
    owner: &'a FrameMouseSelection<'scope>,
    state: RefCell<Option<MouseSelectionCursor>>,
    fallback: P,
}
impl MousePositionIterator<'_, '_> {
    fn Step(&self, forward: bool) {
        let Some(cursor) = self.state.borrow_mut().take() else {
            return;
        };
        let next = self.owner.ReadGeometry(|ctx| {
            let mut iterator = cursor.iterator;
            if forward {
                iterator.Increment(ctx);
            } else {
                iterator.Decrement(ctx);
            }
            MouseSelectionCursor::new(ctx, iterator)
        });
        *self.state.borrow_mut() = next;
    }
    pub fn AtStart(&self) -> bool {
        self.state.borrow().as_ref().is_none_or(|c| c.at_start)
    }
    pub fn AtEnd(&self) -> bool {
        self.state.borrow().as_ref().is_none_or(|c| c.at_end)
    }
    pub fn Position(&self) -> P {
        self.state
            .borrow()
            .as_ref()
            .and_then(|c| c.position)
            .and_then(|p| self.owner.positions.Position(p))
            .unwrap_or_else(|| self.fallback.clone())
    }
    pub fn Node(&self) -> Option<EventTargetRef> {
        self.owner
            .positions
            .targets
            .ResolveTarget(self.state.borrow().as_ref()?.node?)
    }
    pub fn Decrement(&mut self) {
        self.Step(false)
    }
    pub fn Increment(&mut self) {
        self.Step(true)
    }
}
