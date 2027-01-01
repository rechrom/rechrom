// third_party/blink/renderer/platform/fonts/opentype/open_type_caps_support.{h,cc}
use crate::fonts::font_description::{FontDescription, FontSynthesisSmallCaps, FontVariantCaps};
use crate::fonts::simple_font_data::SimpleFontData;
use crate::fonts::small_caps_iterator::SmallCapsBehavior;
use crate::text::implementation::opentype_layout::{
    HasLayoutData, SupportsAatFeature, SupportsOpenTypeFeature,
};

#[derive(Clone, Copy, Eq, PartialEq)]
enum FontSupport {
    Full,
    Fallback,
    None,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum CaseMapIntend {
    Keep,
    Upper,
    Lower,
}

pub(crate) struct OpenTypeCapsSupport {
    requested: FontVariantCaps,
    support: FontSupport,
    synthesis_allowed: bool,
}

impl OpenTypeCapsSupport {
    // open_type_caps_support.cc:43-61,237-304. Query each candidate after
    // fallback selection. A different family may have real caps for this script.
    pub(crate) fn new(
        data: &SimpleFontData,
        description: &FontDescription,
        script: Option<&str>,
    ) -> Self {
        use FontSupport::*;
        use FontVariantCaps::*;
        let requested = description.VariantCaps();
        let support = if requested == kCapsNormal {
            Full
        } else {
            let face = data.PlatformData().RawFont();
            let gsub = face.Table(b"GSUB").filter(|data| HasLayoutData(data));
            let has = |tag: &[u8; 4]| {
                if let Some(table) = gsub {
                    return SupportsOpenTypeFeature(table, script, tag);
                }
                // open_type_caps_support.cc:143-235. Only AAT-only fonts
                // use the feat selectors, never a face with GSUB as well.
                (face.Table(b"morx").is_some_and(|t| !t.is_empty())
                    || face.Table(b"mort").is_some_and(|t| !t.is_empty()))
                    && face
                        .Table(b"feat")
                        .is_some_and(|t| SupportsAatFeature(t, tag))
            };
            match requested {
                kSmallCaps if has(b"smcp") => Full,
                kAllSmallCaps if has(b"smcp") && has(b"c2sc") => Full,
                kPetiteCaps if has(b"pcap") => Full,
                kAllPetiteCaps if has(b"pcap") && has(b"c2pc") => Full,
                kUnicase if has(b"unic") => Full,
                kTitlingCaps if has(b"titl") => Full,
                kPetiteCaps | kUnicase if has(b"smcp") => Fallback,
                kAllPetiteCaps if has(b"smcp") && has(b"c2sc") => Fallback,
                _ => None,
            }
        };
        Self {
            requested,
            support,
            synthesis_allowed: description.GetFontSynthesisSmallCaps()
                == FontSynthesisSmallCaps::kAutoFontSynthesisSmallCaps,
        }
    }

    // open_type_caps_support.cc:63-85
    pub(crate) fn FontFeatureToUse(&self, case: SmallCapsBehavior) -> FontVariantCaps {
        use FontVariantCaps::*;
        match self.support {
            FontSupport::Full => self.requested,
            FontSupport::Fallback => match self.requested {
                kAllPetiteCaps => kAllSmallCaps,
                kPetiteCaps => kSmallCaps,
                kUnicase if case == SmallCapsBehavior::kSmallCapsSameCase => kSmallCaps,
                _ => kCapsNormal,
            },
            FontSupport::None => kCapsNormal,
        }
    }

    pub(crate) fn NeedsRunCaseSplitting(&self) -> bool {
        self.support != FontSupport::Full
            && self.requested != FontVariantCaps::kTitlingCaps
            && self.synthesis_allowed
    }

    // open_type_caps_support.cc:87-141. Unicase uses lowercase backed by
    // smcp if available; otherwise only the capitals need a smaller strike.
    pub(crate) fn NeedsSyntheticFont(&self, case: SmallCapsBehavior) -> bool {
        use FontVariantCaps::*;
        self.support == FontSupport::None
            && self.synthesis_allowed
            && match case {
                SmallCapsBehavior::kSmallCapsSameCase => {
                    matches!(self.requested, kUnicase | kAllSmallCaps | kAllPetiteCaps)
                }
                SmallCapsBehavior::kSmallCapsUppercaseNeeded => matches!(
                    self.requested,
                    kSmallCaps | kPetiteCaps | kAllSmallCaps | kAllPetiteCaps
                ),
                SmallCapsBehavior::kSmallCapsInvalid => false,
            }
    }

    pub(crate) fn NeedsCaseChange(&self, case: SmallCapsBehavior) -> CaseMapIntend {
        match case {
            SmallCapsBehavior::kSmallCapsUppercaseNeeded if self.NeedsSyntheticFont(case) => {
                CaseMapIntend::Upper
            }
            SmallCapsBehavior::kSmallCapsSameCase
                if self.synthesis_allowed
                    && self.support == FontSupport::Fallback
                    && self.requested == FontVariantCaps::kUnicase =>
            {
                CaseMapIntend::Lower
            }
            _ => CaseMapIntend::Keep,
        }
    }
}
