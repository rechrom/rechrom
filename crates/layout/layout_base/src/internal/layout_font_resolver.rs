use font_engine::description::{Font, FontDescription, FontOrientation, SimpleFontData};

use super::layout_input::{FontSmoothing, FontVariation, WritingMode};

// cpp: layoutng/internal/layout_font_resolver.h:18-31
pub struct FontRequest<'a> {
    /// The immutable computed description produced by Style. Layout only
    /// rebinds it to the ConstraintSpace's resolved faces; it must not rebuild
    /// the description from the smaller face-selection key.
    pub base_description: Option<&'a FontDescription>,
    pub size: f64,
    pub specified_size: f64,
    pub letter_spacing: f64,
    pub word_spacing: f64,
    pub writing_mode: WritingMode,
    pub language: &'a str,
    pub families: &'a [String],
    pub weight: f64,
    pub italic: bool,
    pub orientation: FontOrientation,
    pub smoothing: FontSmoothing,
}

impl<'a> FontRequest<'a> {
    // cpp: layoutng/internal/layout_font_resolver.h:30-30
    pub fn new_auto(
        size: f64,
        letter_spacing: f64,
        word_spacing: f64,
        writing_mode: WritingMode,
        language: &'a str,
        families: &'a [String],
        weight: f64,
        italic: bool,
        orientation: FontOrientation,
    ) -> Self {
        Self {
            base_description: None,
            size,
            specified_size: size,
            letter_spacing,
            word_spacing,
            writing_mode,
            language,
            families,
            weight,
            italic,
            orientation,
            smoothing: FontSmoothing::kAuto,
        }
    }

    pub fn WithBaseDescription(mut self, description: &'a FontDescription) -> Self {
        self.base_description = Some(description);
        self.specified_size = description.SpecifiedSize() as f64;
        self.smoothing = match description.FontSmoothing() {
            font_engine::description::FontSmoothingMode::kNoSmoothing => FontSmoothing::kNone,
            font_engine::description::FontSmoothingMode::kAntialiased => FontSmoothing::kAntialiased,
            font_engine::description::FontSmoothingMode::kSubpixelAntialiased => {
                FontSmoothing::kSubpixelAntialiased
            }
            font_engine::description::FontSmoothingMode::kAutoSmoothing => FontSmoothing::kAuto,
        };
        self
    }
}

// cpp: layoutng/internal/layout_font_resolver.h:33-42
// Kept: several resolvers (FontEngine, DeferredFontResolver,
// SharedEngineFontResolver) behind one font-request seam.
// Each resolver is also the pass's Blink FontSelector, which
// Font::new_with_selector resolves through (FontResolverScope installs it).
#[allow(non_snake_case)]
pub trait FontResolver: font_engine::description::FontSelector {
    fn Resolve(&mut self, request: &FontRequest<'_>) -> &mut Font;

    fn FaceIndex(&self, _font_data: *const SimpleFontData) -> usize {
        0
    }

    fn Variations(&self, _font_data: *const SimpleFontData) -> &[FontVariation] {
        &[]
    }
}

// cpp: layoutng/internal/layout_font_resolver.h:44-44
// The current resolver is installed by boundary/input during a layout pass.
pub use super::boundary::input::CurrentFontResolver;

// Layout carries writing-mode context, while font selection only needs the
// resolved orientation. Matching and caching belong entirely to FontEngine.
impl FontResolver for font_engine::FontEngine {
    #[inline(never)]
    fn Resolve(&mut self, request: &FontRequest<'_>) -> &mut Font {
        font_engine::FontEngine::ResolveFont(
            self,
            &font_engine::description::FontRequest {
                base_description: request.base_description,
                size: request.size,
                specified_size: request.specified_size,
                letter_spacing: request.letter_spacing,
                word_spacing: request.word_spacing,
                language: request.language,
                families: request.families,
                weight: request.weight,
                italic: request.italic,
                orientation: request.orientation,
                smoothing: request.smoothing,
            },
        )
    }

    fn FaceIndex(&self, font_data: *const SimpleFontData) -> usize {
        font_engine::FontEngine::FaceIndex(self, font_data)
    }

    fn Variations(&self, font_data: *const SimpleFontData) -> &[FontVariation] {
        font_engine::FontEngine::Variations(self, font_data)
    }
}
