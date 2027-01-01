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

impl LayoutBlockFlow {
    // Blink layout_block_flow.cc:707-744. Invalidate the display item
    // clients and ink bounds of the first formatted line only. The new
    // resolved line style already replaced the old attachment in SetStyle.
    // Keep the originating element's canonical pseudo cache intact.
    pub(crate) fn SetShouldDoFullPaintInvalidationForFirstLine(&mut self) {
        self.CheckIsNotDestroyed();
        debug_assert!(self.ChildrenInline());
        for fragment in self.PhysicalFragments() {
            let mut line = crate::inline_cursor::InlineCursor::from_fragment(fragment);
            if line.IsNull() {
                continue;
            }
            line.MoveToFirstLine();
            if line.IsNull() || !line.Current().UsesFirstLineStyle() {
                continue;
            }
            let mut descendants = line.CursorForDescendants();
            while !descendants.IsNull() {
                let item = unsafe { &*descendants.CurrentItem() };
                if item.IsLayoutObjectDestroyedOrMoved() {
                    descendants.MoveToNextSkippingChildren();
                    continue;
                }
                let object = unsafe { &mut *item.GetMutableLayoutObject() };
                item.GetMutableForPainting().InvalidateInkOverflow();
                object.SetShouldDoFullPaintInvalidation();
                descendants.MoveToNext();
            }
            self.SetShouldDoFullPaintInvalidation();
            return;
        }
    }
}
