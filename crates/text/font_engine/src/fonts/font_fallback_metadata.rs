pub use font_contracts::resources::FontFallbackRole;

/// Immutable facts about one resolved face. `locales` contains BCP-47 tags in
/// preference order; an empty list means the face is language-neutral.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFallbackMetadata {
    pub role: FontFallbackRole,
    pub locales: Vec<String>,
    pub weight: f32,
    pub italic: bool,
}

impl Default for FontFallbackMetadata {
    fn default() -> Self {
        Self {
            role: FontFallbackRole::kFamilyOnly,
            locales: Vec::new(),
            weight: 400.0,
            italic: false,
        }
    }
}
