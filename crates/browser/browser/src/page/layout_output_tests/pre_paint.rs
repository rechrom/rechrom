//! Observe one selected instance at a time, then check their coordination.
mod independent;
mod geometry;
mod walk;
pub(super) use independent::verify_independent_replacements;
use paint::registry::pre_paint::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Default)]
pub(super) struct Calls {
    pub updates: Cell<usize>,
    pub resets: Cell<usize>,
    pub propagation: RefCell<Vec<bool>>,
    pub ancestor_clients: Cell<usize>,
    pub scroll_checks: Cell<usize>,
    isolated: bool,
    scroll_attempts: Cell<usize>,
    applied_scroll: Cell<bool>,
    fixed_background: Cell<usize>,
    flex_items: Cell<usize>,
    changed: Cell<bool>,
    writes: Cell<usize>,
    ratios: RefCell<Vec<f64>>,
    finished: Cell<usize>,
}

pub(super) fn assert_dispatched(calls: &[Rc<Calls>; 6]) {
    calls[0].assert_classified_beyond(0);
    assert!(
        calls[2].changed.take(),
        "property change notification skipped"
    );
    calls[2].assert_culling(PROBE_EXPANSION_RATIO);
    assert_eq!(calls[2].finished.take(), 1, "cull update must finish once");
}

impl Calls {
    pub(super) fn assert_classified_beyond(&self, rebuilt: usize) {
        assert!(
            self.fixed_background.take() > rebuilt,
            "fixed background decision skipped"
        );
        assert!(
            self.flex_items.take() > rebuilt,
            "flex/grid child decision skipped"
        );
    }

    pub(super) fn assert_culling(&self, expected_ratio: f64) {
        let ratios = self.ratios.take();
        assert!(!ratios.is_empty(), "cull mapping skipped");
        assert!(
            ratios.iter().all(|&ratio| ratio == expected_ratio),
            "unexpected cull expansion {ratios:?}"
        );
        assert!(self.writes.take() > 0, "cull rect writes skipped");
    }
}

struct Probe<T>(Rc<Calls>, T);
impl<T> Probe<T> {
    fn update(&self) {
        self.0.updates.set(self.0.updates.get() + 1);
    }
    fn reset(&self) {
        self.0.resets.set(self.0.resets.get() + 1);
    }
}

pub(super) fn assemble(
    [builder, invalidator, updater, object, boxes, cells]: [Option<&Rc<Calls>>; 6],
) -> PrePaintEngine {
    let invalidator_engine = PaintInvalidator::new(
        match object {
            Some(calls) => Box::new(Probe(calls.clone(), ObjectPaintInvalidator)),
            None => Box::new(ObjectPaintInvalidator),
        },
        match boxes {
            Some(calls) => Box::new(Probe(calls.clone(), BoxPaintInvalidator::default())),
            None => Box::new(BoxPaintInvalidator::default()),
        },
        match cells {
            Some(calls) => Box::new(Probe(calls.clone(), TableCellPaintInvalidator)),
            None => Box::new(TableCellPaintInvalidator),
        },
    );
    PrePaintEngine::new(
        Default::default(),
        match builder {
            Some(calls) => Box::new(Probe(calls.clone(), PaintPropertyTreeBuilder)),
            None => Box::new(PaintPropertyTreeBuilder),
        },
        match invalidator {
            Some(calls) => Box::new(Probe(calls.clone(), invalidator_engine)),
            None => Box::new(invalidator_engine),
        },
        match updater {
            Some(calls) => Box::new(Probe(calls.clone(), CullRectUpdater)),
            None => Box::new(CullRectUpdater),
        },
    )
}

impl IPaintPropertyTreeBuilder for Probe<PaintPropertyTreeBuilder> {
    fn ResetForDocument(&mut self) {
        self.reset();
        self.1.ResetForDocument();
    }

    fn EstablishesFixedBackgroundContainingBlock(
        &self,
        fragment: &FragmentPaintData,
        is_root: bool,
    ) -> bool {
        self.0
            .fixed_background
            .set(self.0.fixed_background.get() + 1);
        (self.0.isolated && is_root)
            || self
                .1
                .EstablishesFixedBackgroundContainingBlock(fragment, is_root)
    }

    fn ChildrenAreFlexOrGridItems(&self, fragment: &FragmentPaintData) -> bool {
        self.0.flex_items.set(self.0.flex_items.get() + 1);
        self.1.ChildrenAreFlexOrGridItems(fragment)
    }

    fn ObjectTypeMightNeedPaintProperties(&self, fragment: &FragmentPaintData) -> bool {
        self.1.ObjectTypeMightNeedPaintProperties(fragment)
    }

    fn UpdatePaintProperties(&self, update: PaintPropertyUpdate<'_, '_>) -> ChildTransformContext {
        self.update();
        self.1.UpdatePaintProperties(update)
    }
}

impl IPaintInvalidator for Probe<PaintInvalidator> {
    fn ResetForDocument(&mut self) {
        self.reset();
        self.1.ResetForDocument();
    }

    fn BeginPass(&mut self, root: &FragmentPaintData) {
        self.1.BeginPass(root);
    }

    fn UpdateContext(
        &self,
        fragment: &FragmentPaintData,
        ctx: &mut PaintInvalidatorContext,
    ) -> bool {
        self.1.UpdateContext(fragment, ctx)
    }

    fn GeometryMatchesPrevious(&self, fragment: &FragmentPaintData) -> bool {
        self.1.GeometryMatchesPrevious(fragment)
    }

    fn InvalidatePaint(
        &mut self,
        fragment: &mut FragmentPaintData,
        input: PaintInvalidationInput<'_>,
    ) -> bool {
        self.update();
        let changed = self.1.InvalidatePaint(fragment, input);
        changed || (self.0.isolated && fragment.GetLayoutObject().is_some_and(|o| o.IsTableCell()))
    }

    fn InvalidateAncestorAndPropagate(&mut self, container: &mut FragmentPaintData) -> bool {
        let propagate = self.1.InvalidateAncestorAndPropagate(container);
        if self.0.isolated {
            // Stop at the row, before the normal section and table callbacks.
            self.0.propagation.borrow_mut().push(propagate);
            return false;
        }
        propagate
    }

    fn FinishPass(&mut self) {
        self.1.FinishPass();
    }
}

const PROBE_EXPANSION_RATIO: f64 = 1.25;

impl ICullRectUpdater for Probe<CullRectUpdater> {
    fn ExpansionRatio(&self, _: Option<&PaintResources>) -> f64 {
        PROBE_EXPANSION_RATIO
    }

    fn PaintPropertiesChanged(
        &self,
        cursor: PaintFragmentCursor<'_>,
        fragment: &FragmentPaintData,
        change: PaintPropertyChangeType,
        inputs: CullRectDecisionInputs,
        previous: PaintResult,
    ) {
        self.0.changed.set(true);
        self.1
            .PaintPropertiesChanged(cursor, fragment, change, inputs, previous);
    }

    fn SetFragmentCullRects(
        &self,
        target: FragmentCullRects<'_>,
        rect: Option<PaintRect>,
        contents: Option<PaintRect>,
    ) {
        self.0.writes.set(self.0.writes.get() + 1);
        self.1.SetFragmentCullRects(target, rect, contents);
    }

    fn FinishUpdate(&self, root: PaintFragmentCursor<'_>) {
        self.0.finished.set(self.0.finished.get() + 1);
        self.1.FinishUpdate(root);
    }

    fn ResetForDocument(&mut self) {
        self.reset();
        self.1.ResetForDocument();
    }

    fn HasScrolledEnough(
        &self,
        _: &FragmentPaintData,
        _: Option<&PaintResources>,
        _: Offset,
    ) -> bool {
        self.0.scroll_checks.set(self.0.scroll_checks.get() + 1);
        // Request a refresh even at the initial offset to prove the caller
        // uses this updater's decision.
        true
    }

    fn ShouldUseInfiniteCullRect(
        &self,
        fragment: &FragmentPaintData,
        inherited: bool,
        inputs: CullRectDecisionInputs,
        previous: PaintResult,
    ) -> InfiniteCullRectDecision {
        self.1
            .ShouldUseInfiniteCullRect(fragment, inherited, inputs, previous)
    }

    fn MapCullRect(
        &self,
        input: Option<PaintRect>,
        old: Option<Option<PaintRect>>,
        root: &PropertyTreeState,
        from: &PropertyTreeState,
        to: &PropertyTreeState,
        expansion_ratio: f64,
    ) -> (Option<PaintRect>, bool) {
        self.0.ratios.borrow_mut().push(expansion_ratio);
        self.update();
        self.1
            .MapCullRect(input, old, root, from, to, expansion_ratio)
    }
}

impl IObjectInvalidationEngine for Probe<ObjectPaintInvalidator> {
    fn ResetForDocument(&mut self) {
        self.reset();
        self.1.ResetForDocument();
    }

    fn ComputeReason(
        &self,
        fragment: &FragmentPaintData,
        input: &PaintInvalidationInput<'_>,
    ) -> PaintInvalidationReason {
        if self.0.isolated {
            return PaintInvalidationReason::kPaintProperty;
        }
        self.1.ComputeReason(fragment, input)
    }

    fn Invalidate(&mut self, fragment: &mut FragmentPaintData, reason: PaintInvalidationReason) {
        self.update();
        self.1.Invalidate(fragment, reason);
    }

    fn InvalidateClient(
        &mut self,
        fragment: &mut FragmentPaintData,
        reason: PaintInvalidationReason,
    ) {
        assert_eq!(reason, PaintInvalidationReason::kLayout);
        self.0
            .ancestor_clients
            .set(self.0.ancestor_clients.get() + 1);
        self.1.InvalidateClient(fragment, reason);
    }
}

impl IBoxInvalidationEngine for Probe<BoxPaintInvalidator> {
    fn ResetForDocument(&mut self) {
        self.reset();
        self.1.ResetForDocument();
    }

    fn BeginPass(&mut self, root: &FragmentPaintData) {
        self.1.BeginPass(root);
    }

    fn GeometryMatchesPrevious(&self, fragment: &FragmentPaintData) -> bool {
        self.1.GeometryMatchesPrevious(fragment)
    }

    fn Background(
        &self,
        fragment: &FragmentPaintData,
        input: &PaintInvalidationInput<'_>,
    ) -> BackgroundInvalidation {
        self.1.Background(fragment, input)
    }

    fn InvalidateBox(
        &mut self,
        fragment: &mut FragmentPaintData,
        input: &PaintInvalidationInput<'_>,
        reason: PaintInvalidationReason,
        background: BackgroundInvalidation,
    ) -> PaintInvalidationReason {
        self.update();
        let reason = self.1.InvalidateBox(fragment, input, reason, background);
        if self.0.isolated {
            PaintInvalidationReason::kFullLayer
        } else {
            reason
        }
    }

    fn FinishPass(&mut self) {
        self.1.FinishPass();
    }
}

impl ICellInvalidationEngine for Probe<TableCellPaintInvalidator> {
    fn ResetForDocument(&mut self) {
        self.reset();
        self.1.ResetForDocument();
    }

    fn GeometryChanged(&self, _: &FragmentPaintData, _: Option<Offset>, _: Offset) -> bool {
        self.update();
        // Force a change on the first visit, before a previous size exists.
        true
    }

    fn AncestorUpdate(&self, container: &FragmentPaintData) -> CellAncestorUpdate {
        let update = self.1.AncestorUpdate(container);
        self.0.propagation.borrow_mut().push(update.propagate);
        // Request a client update at the terminal table even without a
        // background. The parent must send it to the supplied object engine.
        CellAncestorUpdate {
            invalidate: !update.propagate,
            ..update
        }
    }
}
