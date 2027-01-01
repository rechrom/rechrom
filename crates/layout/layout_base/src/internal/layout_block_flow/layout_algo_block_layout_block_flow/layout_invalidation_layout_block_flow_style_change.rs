use super::*;

// cpp: layoutng/internal/layout_block_flow.cc:605-624
#[inline(never)]
pub(super) fn LayoutBlockFlowStyleDidChange(
    block: &mut LayoutBlockFlow,
    diff: StyleDifference,
    old_style: *const ComputedStyle,
    new_style: &ComputedStyle,
    style_change_context: &StyleChangeContext,
) {
    block.CheckIsNotDestroyed();
    block
        .block_
        .StyleDidChange(diff, old_style, new_style, style_change_context);
    // The resident SetStyle path marks geometry dirty separately and
    // passes a projected paint difference. Re-evaluate the box role on
    // either transition even when that difference omits NeedsFullLayout.
    // Blink core/layout/layout_block_flow.cc:650-707.
    if diff.NeedsFullLayout()
        || old_style.is_null()
        || unsafe { &*old_style }.SpecifiesColumns() != new_style.SpecifiesColumns()
    {
        block.UpdateForMulticol();
    }
    if !old_style.is_null()
        && unsafe { &*old_style }.CanGeneratePseudoElement(PseudoId::kPseudoIdColumn)
            != new_style.CanGeneratePseudoElement(PseudoId::kPseudoIdColumn)
    {
        block.SetNeedsLayout(&raw const layout_invalidation_reason::kStyleChange);
    }
    let factories = block.FactorySet();
    if diff.needs_reshape() && !factories.is_null() {
        if let Some(inline) = unsafe { &*factories }.inline.as_deref() {
            inline.UpdateInlineStyle(block, old_style, new_style);
        }
    }
}
