#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! CSS and ComputedStyle values named by more than one engine.

// The former foundation::style_values modules (anchor queries, anchor specifier values).
pub mod css;
pub mod style;
pub mod css_bitset;
// Keep a single spelling table per dense CSS ID enum. Derived Debug can
// emit the same pointer and length tables in several downstream crates.
// Use the discriminants as indices and keep the names separate from the
// canonical CSS spellings (which are case-sensitive in serialization).
macro_rules! css_id_enum {
    (pub enum $id:ident {
        #[default]
        kInvalid = 0,
        $($name:ident = $value:literal,)*
    }) => {
        #[repr(i32)]
        #[derive(Clone, Copy, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum $id {
            #[default]
            kInvalid = 0,
            $($name = $value,)*
        }

        impl std::fmt::Debug for $id {
            #[inline(never)]
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                const NAMES: &str = concat!("kInvalid", $(stringify!($name),)*);
                const LENGTHS: &[usize] = &["kInvalid".len(), $(stringify!($name).len(),)*];
                static OFFSETS: [u16; LENGTHS.len() + 1] = {
                    let ids = [0, $($value,)*];
                    let mut offsets = [0; LENGTHS.len() + 1];
                    let mut i = 0;
                    while i < ids.len() {
                        assert!(ids[i] == i);
                        offsets[i + 1] = offsets[i] + LENGTHS[i] as u16;
                        i += 1;
                    }
                    assert!(offsets[i] as usize == NAMES.len());
                    offsets
                };
                let i = *self as usize;
                f.write_str(&NAMES[OFFSETS[i] as usize..OFFSETS[i + 1] as usize])
            }
        }
    };
}

pub mod css_property_id;
pub mod css_registry;
pub mod css_use_counter;
pub mod css_value_id;
pub mod native_system_colors;
pub mod renderer_theme;
pub mod quotes_data;
pub mod scoped_css_name;
pub mod style_aspect_ratio;
pub mod style_constants;
pub mod style_flags;
pub mod style_initial_letter;
pub mod style_name_scope;
pub mod text_decoration_thickness;

pub use css_bitset::{CSSBitset, CSSBitsetBase, CSSBitsetIterator};
pub use css_property_id::*;
pub use css_value_id::*;
pub use native_system_colors::NativeSystemColors;
pub use renderer_theme::{MarkerStyle, RendererTheme, TextTheme};
pub use quotes_data::QuotesData;
pub use scoped_css_name::{
    ScopedCSSName, ScopedCSSNameList, ScopedCSSNameWrapperPtrHashTraits, SvgClipResourceScope, TreeScope,
};
pub use style::{TimelineAxis, TimelineInset, TimelineNamedRange, TimelineScroller};
pub use style_aspect_ratio::{EAspectRatioType, StyleAspectRatio};
pub use style_constants::*;
pub use style_flags::*;
pub use style_initial_letter::StyleInitialLetter;
pub use style_name_scope::{StyleNameScope, StyleNameScopeType};
pub use text_decoration_thickness::TextDecorationThickness;

// The trace policy of these values (foundation/blink_base/heap/trace_traits.h):
// scalar values without layout-heap pointer edges.
macro_rules! impl_untraced_value {
    ($($type:ty),* $(,)?) => {
        $(impl foundation::Traceable for $type {
            fn Trace(&self, _visitor: &mut foundation::Visitor<'_>) {}
        })*
    };
}
impl_untraced_value!(
    TimelineAxis,
    TimelineInset,
    TextDecorationThickness,
    StyleAspectRatio,
    StyleInitialLetter,
);
