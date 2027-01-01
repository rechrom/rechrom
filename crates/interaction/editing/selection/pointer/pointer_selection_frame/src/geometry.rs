// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:72-1524.
//! Flat positions live only inside a frame read. Resolve event targets,
//! markers and focus before layout can reenter the event handler.
use super::{EventTargetRef, FrameMouseSelection, TextGranularity, H, P, S};
use interaction_editing_core::core::editing::{
    editing_position_context::IFlatTreeQuery, selection_hit_test,
};
use layout::values::{EditingPositionOptions, EditingPositionWithAffinity};

impl FrameMouseSelection<'_> {
    fn QueryGeometry<T>(&self, read: impl FnOnce(&dyn IFlatTreeQuery) -> T) -> Option<T> {
        let result = self
            .positions
            .frame
            .WithFlatPositions(self.positions.Locale()?, read);
        if result.is_none() {
            self.Fault("SelectionController native mouse geometry");
        }
        result
    }

    fn ReadPosition(
        &self,
        read: impl FnOnce(&dyn IFlatTreeQuery) -> Option<EditingPositionWithAffinity>,
    ) -> Option<P> {
        self.positions.Position(self.QueryGeometry(read)??)
    }
    pub fn RootEditableHasChildren(&self, n: &EventTargetRef) -> Option<bool> {
        let node = self.positions.NodeId(n)?;
        self.QueryGeometry(|ctx| ctx.RootEditableHasChildren(node))?
    }

    pub fn IsUserNodeDraggable(&self, h: &H) -> bool {
        h.InnerNode()
            .and_then(|n| self.QueryGeometry(|ctx| ctx.NodeIsDraggable(n.Id())))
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
        self.QueryGeometry(|ctx| {
            selection_hit_test::HitTestResultIsMisspelled(
                ctx,
                focused,
                owner.SourceController(),
                p.value,
                page_default,
            )
        })
        .unwrap_or(false)
    }
    pub fn SpellCheckMarkerGroupAtPosition(&self, p: &P) -> Option<(P, P)> {
        let owner = self.MarkerOwner();
        let (a, b) = self.QueryGeometry(|ctx| {
            selection_hit_test::SpellCheckMarkerGroupAtPosition(
                ctx,
                owner.SourceController(),
                p.value,
            )
        })??;
        Some((self.positions.Position(a)?, self.positions.Position(b)?))
    }
    pub fn AnnotationAtHit(&self, h: &H) -> Option<selection_hit_test::MarkerAnnotationType> {
        h.InnerNode()?;
        h.InnerNodeFrame()?;
        let p = self.positions.PositionOfHit(h, false)?;
        let owner = self.MarkerOwner();
        self.QueryGeometry(|ctx| {
            selection_hit_test::AnnotationAtHitPosition(ctx, owner.SourceController(), p.value)
        })?
    }
    pub fn ParentAnchoredPosition(&self, p: &P) -> Option<P> {
        self.ReadPosition(|ctx| ctx.ParentAnchoredPosition(p.value))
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
        self.QueryGeometry(|ctx| ctx.SelectionHasFocus(selection, focused))
            .unwrap_or(false)
    }
    pub fn PositionIsEquivalent(&self, a: &P, b: &P) -> bool {
        self.QueryGeometry(|ctx| ctx.Equivalent(a.value, b.value))
            .unwrap_or(false)
    }
    pub fn ExpandWithGranularity(&self, s: &S, g: TextGranularity) -> S {
        let expanded = s.value.and_then(|selection| {
            self.QueryGeometry(|ctx| ctx.ExpandWithGranularity(selection, g))?
        });
        self.positions.Selection(expanded)
    }
    pub fn FirstPositionInNode(&self, n: &EventTargetRef) -> P {
        let id = self.positions.NodeId(n).expect("live source node");
        self.ReadPosition(|ctx| ctx.FirstPositionInNode(id))
            .expect("source node has first position")
    }
    pub fn LastPositionInNode(&self, n: &EventTargetRef) -> P {
        let id = self.positions.NodeId(n).expect("live source node");
        self.ReadPosition(|ctx| ctx.LastPositionInNode(id))
            .expect("source node has last position")
    }
    pub fn StartRespectingGranularity(&self, p: &P, g: TextGranularity) -> Option<P> {
        self.ReadPosition(|ctx| ctx.StartRespectingGranularity(p.value, g))
    }
    pub fn EndRespectingGranularity(&self, start: &P, p: &P, g: TextGranularity) -> Option<P> {
        self.ReadPosition(|ctx| ctx.EndRespectingGranularity(start.value, p.value, g))
    }
    pub fn PreviousPosition(&self, p: &P) -> Option<P> {
        self.ReadPosition(|ctx| ctx.PreviousPosition(p.value))
    }
    pub fn AdjustAtBidiBoundary(&self, a: &P, b: &P) -> S {
        let selection = self.QueryGeometry(|ctx| ctx.AdjustAtBidiBoundary(a.value, b.value));
        if matches!(selection, Some(None)) {
            self.Fault("SelectionController native mouse geometry");
        }
        self.positions.Selection(selection.flatten())
    }
    /// Run both sides of a user-select range under one layout loan.
    pub fn QueryRange(
        &self,
        node: &EventTargetRef,
        expanded: &S,
        read: impl FnOnce(
            &dyn IFlatTreeQuery,
            u64,
            EditingPositionWithAffinity,
            EditingPositionWithAffinity,
        ) -> Option<(EditingPositionWithAffinity, EditingPositionWithAffinity)>,
    ) -> S {
        let Some(id) = self.positions.NodeId(node) else {
            return self.Empty();
        };
        let Some(selection) = expanded.value else {
            return self.Empty();
        };
        if !std::rc::Rc::ptr_eq(
            expanded.frame.DocumentOwner(),
            self.positions.frame.DocumentOwner(),
        ) {
            return self.Empty();
        }
        let endpoint = |position| EditingPositionWithAffinity {
            position,
            affinity: selection.affinity,
        };
        let range = self
            .QueryGeometry(|tree| {
                read(
                    tree,
                    id,
                    endpoint(selection.anchor),
                    endpoint(selection.focus),
                )
            })
            .flatten();
        self.positions
            .Selection(range.map(|(a, b)| layout::values::DOMSelection {
                anchor: a.position,
                focus: b.position,
                affinity: a.affinity,
            }))
    }
}
