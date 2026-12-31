#![allow(non_snake_case)]

use std::ops::{Deref, DerefMut};

use foundation::{ DowncastFrom, Traceable, Visitor};
use layout_base::internal::layout_inline::LayoutInline;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_style::style::computed_style::ComputedStyle;

// cpp: layoutng_svg/layout_svg_text_path.h:42-53
#[repr(C)]
pub struct LayoutSVGTextPath {
    inline: LayoutInline,
}

impl LayoutSVGTextPath {
    // cpp: layoutng_svg/layout_svg_text_path.cc:73-76
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let mut inline = LayoutInline::new(element);
        inline.SetRuntimeClass(LayoutObjectClass::SvgTextPath);
        inline.SetAlwaysCreateLineBoxes(true);
        Self { inline }
    }

    // cpp: layoutng_svg/layout_svg_text_path.cc:91-96
    pub fn IsChildAllowed(&self, child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        assert!(!child.is_null());
        let child = unsafe { &*child };
        if child.IsText() {
            return child.IsSVGInlineText();
        }
        child.IsSVGInline() && !child.IsSVGTextPath()
    }

    // cpp: layoutng_svg/layout_svg_text_path.h:49-52
    pub fn IsSVG(&self) -> bool {
        true
    }
    pub fn IsSVGInline(&self) -> bool {
        true
    }
    pub fn IsSVGTextPath(&self) -> bool {
        true
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGTextPath"
    }
}

impl Deref for LayoutSVGTextPath {
    type Target = LayoutInline;
    fn deref(&self) -> &Self::Target {
        &self.inline
    }
}
impl DerefMut for LayoutSVGTextPath {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inline
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGTextPath, inline) == 0);
impl Traceable for LayoutSVGTextPath {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.inline.Trace(visitor);
    }
}
impl DowncastFrom<LayoutObject> for LayoutSVGTextPath {
    // cpp: layoutng_svg/layout_svg_text_path.h:55-60
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsSVGTextPath()
    }
}
