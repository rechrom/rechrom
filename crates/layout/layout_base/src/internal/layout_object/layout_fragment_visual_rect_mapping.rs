//! Chromium layout_object.cc:2692-2764. Source TransformState slow path;
//! no fragment geometry export, AbsoluteQuads, or parallel coordinate tree.
use super::*;
use crate::internal::{layout_inline::LayoutInline, layout_view::LayoutView};

impl LayoutObject {
    pub(crate) fn MapVisualRectInternalDispatch(
        &self,
        ancestor: *const LayoutBoxModelObject,
        state: &mut TransformState,
        flags: VisualRectFlags,
    ) -> bool {
        self.CheckIsNotDestroyed();
        // These are owning-class virtuals. LayoutSVGModelObject and
        // LayoutSVGBlock override it (layout_svg_model_object.cc:110-122,
        // layout_svg_block.cc:191-207) with SVGLayoutSupport's mapping, owned
        // by the SVG package; LayoutSVGInline and LayoutSVGInlineText keep the
        // LayoutInline / LayoutText bodies below.
        if self.IsSVGChild()
            && !matches!(
                self.RuntimeClass(),
                LayoutObjectClass::SvgInline
                    | LayoutObjectClass::SvgTSpan
                    | LayoutObjectClass::SvgTextPath
                    | LayoutObjectClass::SvgInlineText
            )
        {
            let algorithms = crate::internal::layout_pass_scope::LayoutPassScope::Algorithms();
            let Some(map) =
                unsafe { algorithms.as_ref() }.and_then(|a| a.svg_support.map_to_visual_rect)
            else {
                std::panic::panic_any(foundation::UnsupportedLayout::new(
                    "SVG visual-rect mapping override is not installed",
                ));
            };
            return map(self, ancestor, state, flags);
        }
        let view = DynamicTo::<LayoutView>(self as *const LayoutObject);
        if !view.is_null() {
            return unsafe { &*view }
                .MapToVisualRectInAncestorSpaceInternal(ancestor, state, flags);
        }
        let box_ = DynamicTo::<LayoutBox>(self as *const LayoutObject);
        if !box_.is_null() {
            return unsafe { &*box_ }
                .MapToVisualRectInAncestorSpaceInternal(ancestor, state, flags);
        }
        let inline = DynamicTo::<LayoutInline>(self as *const LayoutObject);
        if !inline.is_null() {
            return unsafe { &*inline }
                .MapToVisualRectInAncestorSpaceInternal(ancestor, state, flags);
        }
        // Source default virtual, mainly LayoutText: incoming rect is already
        // in its parent's physical coordinate space.
        if std::ptr::eq(self, ancestor.cast()) {
            return true;
        }
        let parent = self.Parent();
        let Some(parent) = (unsafe { parent.as_ref() }) else {
            return true;
        };
        if parent.IsBox() {
            let accumulation = if parent.StyleRef().Preserves3D() && !parent.IsText() {
                TransformState::kAccumulateTransform
            } else {
                TransformState::kFlattenTransform
            };
            if !std::ptr::eq(parent, ancestor.cast())
                && !unsafe { &*DynamicTo::<LayoutBox>(parent) }.MapContentsRectToBoxSpace(
                    state,
                    accumulation,
                    self,
                    flags,
                )
            {
                return false;
            }
        }
        parent.MapToVisualRectInAncestorSpaceInternal(ancestor, state, flags)
    }
}
