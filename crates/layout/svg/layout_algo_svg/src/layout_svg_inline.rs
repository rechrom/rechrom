#![allow(non_snake_case)]

use std::ops::{Deref, DerefMut};

use foundation::{ DowncastFrom, Traceable, Visitor};
use layout_base::inline_cursor::InlineCursor;
use layout_base::internal::layout_box_model_object::PaintLayerType;
use layout_base::internal::layout_inline::LayoutInline;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::layout_text::LayoutText;
use layout_style::style::computed_style::ComputedStyle;

// cpp: layoutng_svg/layout_svg_inline.h:30-51
#[repr(C)]
pub struct LayoutSVGInline {
    inline: LayoutInline,
}

impl LayoutSVGInline {
    // cpp: layoutng_svg/layout_svg_inline.cc:9-11
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let mut inline = LayoutInline::new(element);
        inline.SetRuntimeClass(LayoutObjectClass::SvgInline);
        inline.SetAlwaysCreateLineBoxes(true);
        Self { inline }
    }

    // cpp: layoutng_svg/layout_svg_inline.h:33-48
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGInline"
    }
    pub fn LayerTypeRequired(&self) -> PaintLayerType {
        PaintLayerType::kNoPaintLayer
    }
    pub fn IsSVG(&self) -> bool {
        true
    }
    pub fn IsSVGInline(&self) -> bool {
        true
    }

    // Chromium layout_svg_inline.cc:76-105. Union the canonical, repositioned
    // fragment bounds in SVG user coordinates. The immutable export requests
    // this after layout; do not derive bounds from the unrotated inline box.
    pub fn ObjectBoundingBox(&self) -> gfx::RectF {
        let mut bounds = gfx::RectF::default();
        self.ForEachTextFragmentBounds(|fragment| bounds.Union(fragment));
        bounds
    }

    // layout_svg_inline.cc:66-105,128-165. Keep the individual inline
    // fragments for quads. A valid cursor can have no SVG text descendants.
    pub(crate) fn ForEachTextFragmentBounds(&self, mut emit: impl FnMut(gfx::RectF)) -> bool {
        if !self.IsInLayoutNGInlineFormattingContext() {
            return false;
        }
        let mut cursor = InlineCursor::default();
        cursor.MoveToIncludingCulledInline(self);
        let valid = cursor.IsNotNull();
        while cursor.IsNotNull() {
            let item = unsafe { &*cursor.CurrentItem() };
            if item.IsSvgText() {
                emit(cursor.Current().ObjectBoundingBox(&cursor));
            } else {
                let mut bounds = gfx::RectF::default();
                let mut has_bounds = false;
                let mut descendants = cursor.CursorForDescendants();
                while descendants.IsNotNull() {
                    let item = unsafe { &*descendants.CurrentItem() };
                    if item.IsSvgText() {
                        bounds.Union(descendants.Current().ObjectBoundingBox(&cursor));
                        has_bounds = true;
                    }
                    descendants.MoveToNext();
                }
                if has_bounds {
                    emit(bounds);
                }
            }
            cursor.MoveToNextForSameLayoutObject();
        }
        valid
    }

    // cpp: layoutng_svg/layout_svg_inline.cc:13-24
    pub fn IsChildAllowed(&self, child: *mut LayoutObject, style: &ComputedStyle) -> bool {
        assert!(!child.is_null());
        let child_ref = unsafe { &*child };
        if child_ref.IsText() {
            return child_ref.IsSVGInlineText()
                && !unsafe { &*child.cast::<LayoutText>() }.HasEmptyText();
        }
        if !child_ref.IsSVGInline() && !child_ref.IsSVGInlineText() {
            return false;
        }
        self.IsChildAllowedBase(child, style)
    }
}

impl Deref for LayoutSVGInline {
    type Target = LayoutInline;
    fn deref(&self) -> &Self::Target {
        &self.inline
    }
}
impl DerefMut for LayoutSVGInline {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inline
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGInline, inline) == 0);
impl Traceable for LayoutSVGInline {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.inline.Trace(visitor);
    }
}
impl DowncastFrom<LayoutObject> for LayoutSVGInline {
    // cpp: layoutng_svg/layout_svg_inline.h:52-57
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsSVGInline()
    }
}
