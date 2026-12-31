// The snapshot fixture decorates the same three engines across navigations.
use paint::registry::pre_paint::*;
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

#[derive(Default)]
pub(super) struct Calls {
    pub updates: Cell<usize>,
    pub resets: Cell<usize>,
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

pub(super) fn assemble(calls: &[Rc<Calls>; 3]) -> PrePaintEngine {
    PrePaintEngine::new(
        Default::default(),
        Box::new(Probe(calls[0].clone(), PaintPropertyTreeBuilder)),
        Box::new(Probe(calls[1].clone(), PaintInvalidator::default())),
        Box::new(Probe(calls[2].clone(), CullRectUpdater)),
    )
}

impl IPaintPropertyTreeBuilder for Probe<PaintPropertyTreeBuilder> {
    fn ResetForDocument(&mut self) {
        self.reset();
        self.1.ResetForDocument();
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
        self.1.InvalidatePaint(fragment, input)
    }

    fn InvalidateAncestorAndPropagate(&mut self, container: &mut FragmentPaintData) -> bool {
        self.1.InvalidateAncestorAndPropagate(container)
    }

    fn FinishPass(&mut self) {
        self.1.FinishPass();
    }

    fn PendingDelayedPaintInvalidations(&self) -> &HashSet<u64> {
        self.1.PendingDelayedPaintInvalidations()
    }
}

impl ICullRectUpdater for Probe<CullRectUpdater> {
    fn ResetForDocument(&mut self) {
        self.reset();
        self.1.ResetForDocument();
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
        self.update();
        self.1
            .MapCullRect(input, old, root, from, to, expansion_ratio)
    }
}
