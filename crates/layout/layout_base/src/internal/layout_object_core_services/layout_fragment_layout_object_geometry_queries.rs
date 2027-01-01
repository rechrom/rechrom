use super::*;

impl LayoutObject {
    pub fn ContainingScrollContainer(&self, axis: PhysicalAxis) -> *const LayoutBox {
        LayoutObjectContainingScrollContainer(self, axis)
    }
}

#[inline(never)]
pub(super) fn LayoutObjectContainingScrollContainer(
    object: &LayoutObject,
    axis: PhysicalAxis,
) -> *const LayoutBox {
    object.CheckIsNotDestroyed();
    let mut ancestor = object.Parent();
    while !ancestor.is_null() {
        let box_ = DynamicTo::<LayoutBox>(ancestor);
        if !box_.is_null() {
            let box_ = unsafe { &*box_ };
            let style = box_.StyleRef();
            // Chromium walks actual scroll owners before filtering axes. The
            // LayoutView is the viewport scroller on both axes whatever its
            // propagated overflow (StyleResolver::PropagateStyleToViewport).
            if box_.IsScrollContainer()
                && (box_.IsLayoutView()
                    || (axis == PhysicalAxis::kVertical && style.IsOverflowValueScrollableY())
                    || (axis == PhysicalAxis::kHorizontal && style.IsOverflowValueScrollableX()))
            {
                return box_ as *const LayoutBox;
            }
        }
        ancestor = unsafe { &*ancestor }.Parent();
    }
    std::ptr::null()
}
