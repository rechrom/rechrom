//! Immutable font resources shared by document, layout and paint snapshots.
//! The catalog retains face data independently of any live resolver.
use crate::description::FontSelectionRange;
use crate::resolved_font_features::ResolvedFontFeatures;
pub use crate::shared_font_bytes::{FontStorageId, PlatformFont, SharedFontBytes};
use foundation::FontVariation;
use std::sync::Arc;

// cpp: font_engine/fonts/font_backend.h:25-32
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FontBackendGlyphMetrics {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub advance: f32,
}

// Platform font-catalog metadata used by FontFallbackIterator's translated
// selection stages.  The browser owns discovery of concrete platform faces;
// FontEngine owns character-, locale-, and presentation-sensitive selection.

// cpp: font_engine/fonts/font_fallback_iterator.cc:99-198
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FontFallbackRole {
    /// A CSS family face (for example @font-face). It participates only when
    /// its family was requested and never leaks into platform fallback.
    #[default]
    kFamilyOnly,
    /// A normal system text face. This is also the safe default for embedders
    /// which explicitly publish a platform fallback catalog.
    kText,
    /// A monochrome symbol face, including text-presentation emoji.
    kSymbol,
    /// A color emoji face.
    kEmoji,
    /// A face with OpenType math coverage.
    kMath,
    /// The platform last-resort face. It is tried after character-bearing
    /// system candidates and before the first family candidate's .notdef.
    kLastResort,
}

// cpp: layoutng/internal/layout_input.h:1018-1023
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontUnicodeRange {
    pub start: u32,
    pub end: u32,
}
impl Default for FontUnicodeRange {
    fn default() -> Self {
        Self {
            start: 0,
            end: 0x10ffff,
        }
    }
}

// cpp: layoutng/internal/layout_input.h:1031-1052
#[derive(Clone, Debug, PartialEq)]
pub struct FontFace {
    pub family: String,
    pub resolved_family: String,
    pub metrics_family: String,
    pub weight: f64,
    /// Explicit @font-face weight, including a single declared value.
    /// For auto or an omitted descriptor the font supplies the design bounds.
    /// The scalar weight remains the nominal match weight of catalog faces.
    pub weight_range: Option<FontSelectionRange>,
    /// Explicit CSS width capabilities. An automatic width uses the
    /// selected variable face's design bounds when instantiating it.
    pub width_range: Option<FontSelectionRange>,
    pub italic: bool,
    // Shared immutable bytes: aliases and layout snapshots must not copy font files.
    pub bytes: SharedFontBytes,
    pub face_index: u32,
    pub variations: Vec<FontVariation>,
    /// Feature defaults from the selected `@font-face` descriptor. Element
    /// `font-feature-settings` and `font-variant-*` values retain precedence.
    pub font_feature_settings: ResolvedFontFeatures,
    pub unicode_ranges: Vec<FontUnicodeRange>,
    /// Platform-catalog classification consumed by FontEngine's fallback
    /// iterator. This does not affect an explicitly requested family.
    pub fallback_role: FontFallbackRole,
    /// BCP-47 locales for which the platform catalog prefers this face.
    pub fallback_locales: Vec<String>,
}

/// Immutable font-resource catalog passed between engine boundaries.
///
/// Cloning this value retains the same catalog allocation. Hosts may still
/// mutate a private snapshot through `DerefMut`; `Arc::make_mut` then performs
/// copy-on-write, so the retained Layout/Paint snapshots remain immutable.
#[derive(Clone, Debug, Default)]
pub struct FontFaceCatalog(Arc<Vec<FontFace>>);

impl FontFaceCatalog {
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl From<Vec<FontFace>> for FontFaceCatalog {
    fn from(faces: Vec<FontFace>) -> Self {
        Self(Arc::new(faces))
    }
}

impl std::ops::Deref for FontFaceCatalog {
    type Target = Vec<FontFace>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for FontFaceCatalog {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}

impl<'a> IntoIterator for &'a FontFaceCatalog {
    type Item = &'a FontFace;
    type IntoIter = std::slice::Iter<'a, FontFace>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut FontFaceCatalog {
    type Item = &'a mut FontFace;
    type IntoIter = std::slice::IterMut<'a, FontFace>;

    fn into_iter(self) -> Self::IntoIter {
        Arc::make_mut(&mut self.0).iter_mut()
    }
}

impl PartialEq for FontFaceCatalog {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || self.0 == other.0
    }
}
impl Default for FontFace {
    fn default() -> Self {
        Self {
            family: String::new(),
            resolved_family: String::new(),
            metrics_family: String::new(),
            weight: 400.0,
            weight_range: None,
            width_range: None,
            italic: false,
            bytes: SharedFontBytes::default(),
            face_index: 0,
            variations: Vec::new(),
            font_feature_settings: Vec::new(),
            unicode_ranges: Vec::new(),
            fallback_role: FontFallbackRole::kFamilyOnly,
            fallback_locales: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_writes_detach_face_metadata_but_retain_font_storage() {
        let mut catalog = FontFaceCatalog::from(vec![FontFace {
            family: "Example".into(),
            bytes: SharedFontBytes::from_static(b"shared resource"),
            ..Default::default()
        }]);
        let published = catalog.clone();
        assert!(catalog.ptr_eq(&published));

        catalog[0].weight = 700.;
        assert!(!catalog.ptr_eq(&published));
        assert_eq!(published[0].weight, 400.);
        assert!(SharedFontBytes::ptr_eq(
            &catalog[0].bytes,
            &published[0].bytes
        ));
        drop(catalog);
        assert_eq!(published[0].bytes.as_ref(), b"shared resource");
    }
}
