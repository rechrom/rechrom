//! Blink `FontSelector` and the `Font(FontDescription, FontSelector*)`
//! constructor (third_party/blink/renderer/platform/fonts/font_selector.h and
//! font.cc at Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
//!
//! Blink builds a Font inside platform/fonts from a description and the
//! selector core hands it; the selector (CSSFontSelector) is implemented in
//! core and resolves families lazily through the Font's FontFallbackList.
//! Here the selector is the font resolver of the current layout pass: the
//! layout boundary installs it with a `FontSelectorScope`, `Font::
//! GetFontSelector` returns it, and `Font::new_with_selector` resolves the
//! description through it. No font_engine symbol is defined by a higher crate.

#![allow(non_snake_case)]

use std::cell::Cell;
use std::marker::PhantomData;
use std::ptr::NonNull;

use super::font::Font;
use super::font_description::FontDescription;
use super::font_family::FontFamily;
use crate::resolver::FontRequest;

// cpp: third_party/blink/renderer/platform/fonts/font_selector.h:34-120
// Kept: Chromium virtual FontSelector; its implementations (CSSFontSelector's
// stand-in, the layout pass font resolvers) live in core/layout, above this
// crate, so it is the one upward facet font_engine exposes for selection.
pub trait FontSelector {
    /// Resolves one request into the selector-owned Font. The returned Font
    /// stays alive while the selector does.
    fn ResolveFont(&mut self, request: &FontRequest<'_>) -> &mut Font;
}

// FontEngine is the selector of a pass that owns its own engine.
impl FontSelector for crate::FontEngine {
    #[inline(never)]
    fn ResolveFont(&mut self, request: &FontRequest<'_>) -> &mut Font {
        crate::FontEngine::ResolveFont(self, request)
    }
}

thread_local! {
    static CURRENT_FONT_SELECTOR: Cell<Option<NonNull<dyn FontSelector>>> =
        const { Cell::new(None) };
}

/// Installs the selector of the current layout pass on this document
/// sequence and restores the previous one on drop (scopes nest LIFO).
pub struct FontSelectorScope {
    previous_: Option<NonNull<dyn FontSelector>>,
    // Sequence-confined: the slot is thread-local.
    _not_send: PhantomData<*mut ()>,
}

impl FontSelectorScope {
    /// # Safety
    /// `selector` must stay valid, and must not be moved or dropped, until
    /// this scope is dropped.
    pub unsafe fn new(selector: NonNull<dyn FontSelector>) -> Self {
        let previous_ = CURRENT_FONT_SELECTOR.with(|current| current.replace(Some(selector)));
        Self {
            previous_,
            _not_send: PhantomData,
        }
    }
}

impl Drop for FontSelectorScope {
    fn drop(&mut self) {
        CURRENT_FONT_SELECTOR.with(|current| {
            assert!(current.get().is_some(), "current_font_selector");
            current.set(self.previous_);
        });
    }
}

/// The selector installed for the current layout pass, if any.
pub(crate) fn CurrentFontSelector() -> Option<NonNull<dyn FontSelector>> {
    CURRENT_FONT_SELECTOR.with(Cell::get)
}

// cpp: third_party/blink/renderer/platform/fonts/font.cc:62-66
// Font::Font(const FontDescription&, FontSelector*) constructs the
// FontFallbackList over the selector. The family chain, size, spacing,
// weight and slope of the description form the selector request; the
// selector-owned result keeps its engine-owned lazy fallback source.
pub(crate) fn FontFromSelector(
    description: &FontDescription,
    selector: Option<NonNull<dyn FontSelector>>,
) -> Font {
    let mut families = Vec::<String>::new();
    let mut family: *const FontFamily = description.Family();
    while !family.is_null() && !unsafe { &*family }.FamilyName().IsNull() {
        let current = unsafe { &*family };
        families.push(current.FamilyName().Utf8());
        family = current.Next();
    }

    let request = FontRequest::new_auto(
        description.ComputedSize() as f64,
        description.LetterSpacing() as f64,
        description.WordSpacing() as f64,
        "",
        &families,
        description.Weight().RawValue() as f64 / 4.0,
        description.Style().RawValue() >= 14 * 4,
        description.Orientation(),
    )
    .WithBaseDescription(description);
    let selector = selector.expect("Font(FontDescription, FontSelector*) needs a font selector");
    let resolved = unsafe { &mut *selector.as_ptr() }.ResolveFont(&request);
    // Retain the engine-owned lazy fallback source. Projecting the catalog
    // through OrderedFontData would eagerly admit all fallback faces.
    resolved.CloneWithDescription(description.clone())
}
