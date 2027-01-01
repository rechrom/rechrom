// C++: font_engine/fonts/font.h, font_data.cc, and font_services.cc.
// FontFallbackList is only forward-declared in the supplied source; its
// pointer identity is retained. FontSelector and the selector constructor live
// in font_selector.rs.
use foundation::{LayoutUnit, Member, TabSize, Traceable, Visitor};

use super::font_description::{FontDescription, FontVariantCaps};
use super::font_fallback_iterator::FontFallbackIterator;
use super::font_fallback_metadata::FontFallbackMetadata;
use super::font_fallback_priority::FontFallbackPriority;
use super::shaping::font_features::{FontFeatureRange, FontFeatureRanges};
use super::simple_font_data::SimpleFontData;
use super::text_fragment_paint_info::TextFragmentPaintInfo;
use crate::resolver::ResolvedFontSource;
use std::cell::OnceCell;
use std::rc::Rc;

// C++ forward declarations; these uninhabited Rust types cannot be created.
pub enum FontFallbackList {}
pub use super::font_selector::FontSelector;


// font_fallback_list.cc:226-262. Font owns the resolved fallback list
// here. Features depend on its description, never on a particular run.
struct ComputedFontFeatures {
    ranges: FontFeatureRanges,
    simple: bool,
}

// cpp: font_engine/fonts/font.h:67-229
#[derive(Clone)]
pub struct Font {
    font_description_: FontDescription,
    font_fallback_list_: Member<FontFallbackList>,
    primary_font_: Member<SimpleFontData>,
    fallback_fonts_: Vec<Member<SimpleFontData>>,
    fallback_metadata_: Vec<FontFallbackMetadata>,
    font_group_length_: usize,
    can_shape_word_by_word_: std::cell::Cell<Option<bool>>,
    font_features_: OnceCell<Rc<ComputedFontFeatures>>,
    fallback_source_: Option<Rc<ResolvedFontSource>>,
}

// cpp: font_engine/fonts/font_data.cc:31
impl Default for Font {
    fn default() -> Self {
        Self {
            font_description_: FontDescription::default(),
            font_fallback_list_: Member::default(),
            primary_font_: Member::default(),
            fallback_fonts_: Vec::new(),
            fallback_metadata_: Vec::new(),
            font_group_length_: 0,
            can_shape_word_by_word_: std::cell::Cell::new(None),
            font_features_: OnceCell::new(),
            fallback_source_: None,
        }
    }
}

#[allow(non_snake_case)]
impl Font {
    // cpp: font_engine/fonts/font_services.cc:111-116
    pub fn TextInkBounds(&self, text_info: &TextFragmentPaintInfo) -> gfx::RectF {
        if self.ShouldSkipDrawing() || text_info.shape_result.is_null() {
            return gfx::RectF::default();
        }
        unsafe { &*text_info.shape_result }.ComputeInkBounds()
    }
    /// Ink of the original text run using this font's selected shaper.
    /// Blink platform/fonts/plain_text_painter.cc:179-183.
    pub fn PlainTextInkBounds(&self, text: &[u16], direction: foundation::TextDirection) -> gfx::RectF {
        let mut bounds = gfx::RectF::default();
        crate::plain_text_painter::PlainTextPainter::ComputeInlineSizeForFont(
            self, text, direction, false, Some(&mut bounds),
        );
        bounds
    }

    // cpp: font_engine/fonts/font_data.cc:33
    pub fn new(description: FontDescription) -> Self {
        Self {
            font_description_: description,
            ..Self::default()
        }
    }

    // cpp: font_engine/fonts/font_data.cc:35-40
    pub fn new_with_primary(
        description: FontDescription,
        primary_font: *const SimpleFontData,
    ) -> Self {
        assert!(!primary_font.is_null());
        let member = Member::from_ptr(primary_font.cast_mut());
        Self {
            font_description_: description,
            font_fallback_list_: Member::default(),
            primary_font_: member,
            fallback_fonts_: vec![member],
            fallback_metadata_: vec![FontFallbackMetadata::default()],
            font_group_length_: 1,
            can_shape_word_by_word_: std::cell::Cell::new(None),
            font_features_: OnceCell::new(),
            fallback_source_: None,
        }
    }

    // cpp: font_engine/fonts/font_data.cc:42-44
    pub fn new_with_ordered_fonts(
        description: FontDescription,
        ordered_fonts: &[*const SimpleFontData],
    ) -> Self {
        let primary_font = *ordered_fonts
            .first()
            .expect("ordered fonts must be nonempty");
        Self::new_with_ordered_fonts_and_primary(description, ordered_fonts, primary_font)
    }

    // cpp: font_engine/fonts/font_data.cc:46-59
    pub fn new_with_ordered_fonts_and_primary(
        description: FontDescription,
        ordered_fonts: &[*const SimpleFontData],
        primary_font: *const SimpleFontData,
    ) -> Self {
        let metadata = vec![FontFallbackMetadata::default(); ordered_fonts.len()];
        Self::new_with_fallback_metadata(
            description,
            ordered_fonts,
            primary_font,
            &metadata,
            ordered_fonts.len(),
        )
    }

    /// Constructor used by the Browser -> LayoutNG -> FontEngine catalog
    /// boundary. Family membership is request-specific; the immutable role and
    /// locale metadata remains attached to each resolved face.
    pub fn new_with_fallback_metadata(
        description: FontDescription,
        ordered_fonts: &[*const SimpleFontData],
        primary_font: *const SimpleFontData,
        fallback_metadata: &[FontFallbackMetadata],
        font_group_length: usize,
    ) -> Self {
        assert!(!ordered_fonts.is_empty());
        assert!(!primary_font.is_null());
        assert_eq!(ordered_fonts.len(), fallback_metadata.len());
        assert!(font_group_length <= ordered_fonts.len());
        let mut fallback_fonts = Vec::with_capacity(ordered_fonts.len());
        for font in ordered_fonts {
            assert!(!font.is_null());
            fallback_fonts.push(Member::from_ptr(font.cast_mut()));
        }
        Self {
            font_description_: description,
            font_fallback_list_: Member::default(),
            primary_font_: Member::from_ptr(primary_font.cast_mut()),
            fallback_fonts_: fallback_fonts,
            fallback_metadata_: fallback_metadata.to_vec(),
            font_group_length_: font_group_length,
            can_shape_word_by_word_: std::cell::Cell::new(None),
            font_features_: OnceCell::new(),
            fallback_source_: None,
        }
    }

    /// Retain the catalog source without resolving its fallback faces. The
    /// primary is already resolved for metrics; shaping resolves other faces
    /// only as the iterator reaches their stage.
    pub(crate) fn new_with_lazy_fallbacks(
        description: FontDescription,
        source: Rc<ResolvedFontSource>,
        primary_font: *const SimpleFontData,
        fallback_metadata: &[FontFallbackMetadata],
        font_group_length: usize,
    ) -> Self {
        assert!(!primary_font.is_null());
        assert!(!fallback_metadata.is_empty());
        assert!(font_group_length <= fallback_metadata.len());
        Self {
            font_description_: description,
            primary_font_: Member::from_ptr(primary_font.cast_mut()),
            fallback_metadata_: fallback_metadata.to_vec(),
            font_group_length_: font_group_length,
            can_shape_word_by_word_: std::cell::Cell::new(None),
            fallback_source_: Some(source),
            ..Self::default()
        }
    }

    pub fn CloneWithDescription(&self, description: FontDescription) -> Self {
        let mut result = self.clone();
        result.font_description_ = description;
        result.can_shape_word_by_word_.set(None);
        result.font_features_.take();
        result
    }

    pub(crate) fn FontDataCount(&self) -> usize {
        self.fallback_metadata_.len()
    }

    pub(crate) fn FontDataAt(&self, index: usize) -> *const SimpleFontData {
        if let Some(source) = &self.fallback_source_ {
            source.FontDataAt(index)
        } else {
            self.fallback_fonts_[index].Get()
        }
    }

    pub fn WillUseFontData(&self, text: &[u16]) {
        if let Some(source) = &self.fallback_source_ {
            source.WillUseFontData(text);
        }
    }
    pub(crate) fn WillUseFallbackFontData(&self, index: usize, hints: &[u32]) {
        if let Some(source) = &self.fallback_source_ {
            source.WillUseFallbackFontData(index, hints);
        }
    }

    pub(crate) fn ReportMissing(&self, text: &[u16], priority: FontFallbackPriority) {
        if let Some(source) = &self.fallback_source_ {
            source.ReportMissing(text, priority);
        }
    }

    pub fn ShapeCacheRevision(&self) -> u64 {
        self.fallback_source_
            .as_ref()
            .map_or(0, |source| source.ShapeCacheRevision())
    }

    pub(crate) fn SystemFallbackRanks(
        &self,
        text: &[u16],
        priority: FontFallbackPriority,
    ) -> Option<Vec<Option<usize>>> {
        self.fallback_source_
            .as_ref()?
            .SystemFallbackRanks(text, priority)
    }

    pub(crate) fn CreateFontFallbackIterator(
        &self,
        priority: FontFallbackPriority,
    ) -> FontFallbackIterator<'_> {
        FontFallbackIterator::new(self, priority)
    }

    // cpp: font_engine/fonts/font.h:70-71
    // cpp: third_party/blink/renderer/platform/fonts/font.cc:62-66
    // Constructed inside platform/fonts with the selector passed in, as
    // Blink's Font(const FontDescription&, FontSelector*); the selector comes
    // from GetFontSelector (the current layout pass's font resolver).
    pub fn new_with_selector(
        description: FontDescription,
        selector: Option<std::ptr::NonNull<dyn FontSelector>>,
    ) -> Self {
        super::font_selector::FontFromSelector(&description, selector)
    }

    // cpp: font_engine/fonts/font.h:83-88
    pub fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.font_fallback_list_);
        visitor.Trace(&self.primary_font_);
        // The fallback source roots its resolved faces with Persistents.
        for font in &self.fallback_fonts_ {
            visitor.Trace(font);
        }
    }

    // cpp: font_engine/fonts/font.h:92-94
    pub fn GetFontDescription(&self) -> &FontDescription {
        &self.font_description_
    }

    // cpp: font_engine/fonts/font.h:168-170
    pub fn OrderedFontData(&self) -> &[Member<SimpleFontData>] {
        &self.fallback_fonts_
    }

    pub fn FallbackMetadata(&self) -> &[FontFallbackMetadata] {
        &self.fallback_metadata_
    }

    pub fn FontGroupLength(&self) -> usize {
        self.font_group_length_
    }

    /// Compatibility inspection helper. Production shaping advances a live
    /// iterator with newly missing clusters instead of precomputing this list.
    pub fn FallbackOrderForHint(
        &self,
        hint: u32,
        priority: FontFallbackPriority,
    ) -> Vec<Member<SimpleFontData>> {
        let mut iterator = self.CreateFontFallbackIterator(priority);
        let mut result = Vec::new();
        while let Some(font) = iterator.Next(&[hint]) {
            result.push(Member::from_ptr(font.cast_mut()));
        }
        result
    }

    // cpp: font_engine/fonts/font.h:207
    pub fn NullifyForTesting(&mut self) {
        self.font_fallback_list_.Clear();
    }

    // cpp: font_engine/fonts/font_services.cc:29
    pub fn PrimaryFont(&self) -> *const SimpleFontData {
        self.primary_font_.Get()
    }

    // cpp: font_engine/fonts/font_services.cc:31-35
    pub fn PrimaryFontWithDigitZero(&self) -> *const SimpleFontData {
        let primary = self.PrimaryFont();
        if !primary.is_null() && unsafe { (&*primary).ZeroGlyph() } != 0 {
            primary
        } else {
            std::ptr::null()
        }
    }

    // cpp: font_engine/fonts/font_services.cc:37-41
    pub fn PrimaryFontWithCjkWater(&self) -> *const SimpleFontData {
        let primary = self.PrimaryFont();
        if !primary.is_null() && unsafe { (&*primary).IdeographicInlineSize().is_some() } {
            primary
        } else {
            std::ptr::null()
        }
    }

    // cpp: font_engine/fonts/font_services.cc:43-45
    pub fn PrimaryFontForTabSize(&self) -> *const SimpleFontData {
        self.PrimaryFont()
    }

    // cpp: font_engine/fonts/font_services.cc:47
    // Blink reads the selector from the Font's FontFallbackList. Fonts here
    // outlive the per-pass resolver, so they do not retain it; the selector
    // is the one installed for the current layout pass (FontSelectorScope).
    pub fn GetFontSelector(&self) -> Option<std::ptr::NonNull<dyn FontSelector>> {
        super::font_selector::CurrentFontSelector()
    }

    // cpp: font_engine/fonts/font_services.cc:49-53
    pub fn SpaceWidth(&self) -> f32 {
        let primary = self.PrimaryFont();
        if primary.is_null() {
            0.0
        } else {
            (unsafe { (&*primary).SpaceWidth() }) + self.font_description_.LetterSpacing()
        }
    }

    // cpp: font_engine/fonts/font_services.cc:55-63
    pub fn TabWidthInternal(
        &self,
        font_data: *const SimpleFontData,
        tab_size: &TabSize,
    ) -> (f32, bool) {
        if font_data.is_null() {
            return (0.0, false);
        }
        (
            tab_size.GetPixelSize(
                unsafe { &*font_data }.SpaceWidth(),
                self.font_description_.LetterSpacing(),
                self.font_description_.WordSpacing(),
            ),
            true,
        )
    }

    // cpp: font_engine/fonts/font_services.cc:65-82
    pub fn TabWidth(&self, font_data: *const SimpleFontData, tab_size: &TabSize) -> f32 {
        self.TabWidthInternal(font_data, tab_size).0
    }

    pub fn TabWidthAt(
        &self,
        font_data: *const SimpleFontData,
        tab_size: &TabSize,
        position: f32,
    ) -> f32 {
        let width = self.TabWidth(font_data, tab_size);
        if width <= 0.0 {
            return 0.0;
        }
        let remainder = position % width;
        if remainder != 0.0 {
            width - remainder
        } else {
            width
        }
    }

    pub fn TabWidthLayoutUnit(&self, tab_size: &TabSize, position: LayoutUnit) -> LayoutUnit {
        LayoutUnit::FromFloatRound(self.TabWidthAt(
            self.primary_font_.Get(),
            tab_size,
            position.ToFloat(),
        ))
    }

    // cpp: font_engine/fonts/font_services.cc:84-86
    pub fn TextAutoSpaceInlineSize(&self) -> f32 {
        let primary = self.PrimaryFont();
        if primary.is_null() {
            0.0
        } else {
            unsafe { (&*primary).TextAutoSpaceInlineSize() }
        }
    }

    // cpp: third_party/blink/renderer/platform/fonts/font_fallback_list.cc:226-262.
    // The NGShapeCache key only contains the global description features.
    // Alternates depend on the face and caps are resolved while shaping.
    fn ComputeFontFeatures(&self) -> &ComputedFontFeatures {
        self.font_features_.get_or_init(|| {
            let description = &self.font_description_;
            let mut ranges = FontFeatureRanges::new();
            FontFeatureRange::FromFontDescription(description, &mut ranges);
            let simple = ranges.iter().all(|f| f.start == 0 && f.end == u32::MAX)
                && description.FontVariantAlternatesValue().is_none()
                && description.VariantCaps() == FontVariantCaps::kCapsNormal;
            Rc::new(ComputedFontFeatures { ranges, simple })
        })
    }

    pub fn GetFontFeatures(&self) -> &[FontFeatureRange] {
        &self.ComputeFontFeatures().ranges
    }

    pub fn HasSimpleFontFeatures(&self) -> bool {
        !self.HasCustomFont() && self.ComputeFontFeatures().simple
    }

    // cpp: font_engine/fonts/font_services.cc:97-101
    pub fn CanShapeWordByWord(&self) -> bool {
        // FontFallbackList::ComputeCanShapeWordByWord, cc264-286.
        if let Some(value) = self.can_shape_word_by_word_.get() {
            return value;
        }
        let features = self.font_description_.GetTypesettingFeatures();
        let value = if features == 0 {
            true
        } else {
            let mut primary = self.PrimaryFont();
            let mut load_custom = true;
            for index in 0..self.FontGroupLength() {
                let candidate = self.FontDataAt(index);
                let Some(data) = (unsafe { candidate.as_ref() }) else {
                    break;
                };
                if !data.IsLoadingFallback() {
                    primary = candidate;
                    break;
                }
                if load_custom {
                    load_custom = false;
                    if let Some(custom) = data.GetCustomFontData() {
                        custom.BeginLoadIfNeeded();
                    }
                }
            }
            unsafe { primary.as_ref() }.is_some_and(|primary| {
                !primary
                    .PlatformData()
                    .HasSpaceInLigaturesOrKerning(features)
            })
        };
        self.can_shape_word_by_word_.set(Some(value));
        value
    }

    pub fn SetCanShapeWordByWordForTesting(&mut self, value: bool) {
        self.can_shape_word_by_word_.set(Some(value));
    }
    pub fn NullifyPrimaryFontForTesting(&mut self) {
        self.primary_font_.Clear();
    }
    pub fn ShouldSkipDrawing(&self) -> bool {
        false
    }
    pub fn HasCustomFont(&self) -> bool {
        let primary = self.PrimaryFont();
        !primary.is_null() && unsafe { (&*primary).IsCustomFont() }
    }
    pub fn IsFallbackValid(&self) -> bool {
        !self.PrimaryFont().is_null()
    }
}

// cpp: font_engine/fonts/font_services.cc:24-27
impl PartialEq for Font {
    fn eq(&self, other: &Self) -> bool {
        self.primary_font_ == other.primary_font_
            && self.font_description_ == other.font_description_
    }
}

impl Traceable for Font {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        Font::Trace(self, visitor);
    }
}
