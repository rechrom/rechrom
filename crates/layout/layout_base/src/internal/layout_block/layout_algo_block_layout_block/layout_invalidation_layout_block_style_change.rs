use super::*;

// cpp: layoutng/internal/layout_block.cc:340-379
#[inline(never)]
pub(super) fn LayoutBlockStyleDidChange(
    block: &mut LayoutBlock,
    diff: StyleDifference,
    old_style: *const ComputedStyle,
    new_style: &ComputedStyle,
    style_change_context: &StyleChangeContext,
) {
    block.CheckIsNotDestroyed();
    let update_svg_text = diff.transform_changed() && block.HasSVGTextDescendants();
    let svg = update_svg_text.then(|| {
        let svg = unsafe { block.FactorySet().as_ref() }
            .and_then(|set| set.svg.as_deref())
            .unwrap_or_else(|| {
                std::panic::panic_any(UnsupportedLayout::new("SVG layout module is not installed"))
            });
        (svg, svg.SvgBlockTextScale(block))
    });
    block
        .box_
        .StyleDidChange(diff, old_style, new_style, style_change_context);
    if !old_style.is_null() && !block.Parent().is_null() {
        if unsafe { &*old_style }.GetPosition() != new_style.GetPosition()
            && new_style.GetPosition() != EPosition::kStatic
        {
            let cb = block.ContainingBlock();
            if !cb.is_null() {
                unsafe { &mut *cb }.RemovePositionedObjects(block as *mut _ as *mut LayoutObject);
            }
        }
    }
    block.PropagateStyleToAnonymousChildren();
    if let Some((svg, old_squared_scale)) = svg {
        svg.UpdateSvgBlockStyle(block, old_squared_scale, old_style, new_style);
    }
}
