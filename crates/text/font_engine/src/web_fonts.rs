//! CSS face activation is pure font selection; the resource owner completes
//! the emitted rule IDs. Blink: CSSFontSelectorBase/CSSSegmentedFontFace.
use crate::description::FontSelectionRange;
use crate::resolver::SegmentedFacesByFamily;
use font_contracts::matching::FontSelectionAlgorithm;
use crate::{FontDescription, FontUnicodeRange};

#[derive(Clone, Debug, PartialEq)]
pub struct WebFontFace {
    pub rule_id: u64,
    pub family: String,
    pub weight: FontSelectionRange,
    pub width: FontSelectionRange,
    pub italic: bool,
    pub unicode_ranges: Vec<FontUnicodeRange>,
    pub loaded: bool,
    pub failed: bool,
}

impl WebFontFace {
    fn Covers(&self, character: u32) -> bool {
        self.unicode_ranges.is_empty()
            || self
                .unicode_ranges
                .iter()
                .any(|r| (r.start..=r.end).contains(&character))
    }
}

pub(crate) enum WebFontSearch<'a> {
    Primary,
    // Include any unloaded unicode-range shards of the next available
    // family. None means that only platform fallback remains.
    Through(Option<&'a foundation::AtomicString>),
}

// FontFaceCache::CapabilitiesSet::AddFontFace (font_face_cache.cc:83-96).
// Every unicode-range shard with the same selection capabilities belongs
// to one CSSSegmentedFontFace. Preserve the first declaration of each group
// for equal ranks, and declaration order inside the group for reverse lookup.
#[derive(Default)]
struct CSSSegmentedFontFace {
    width: FontSelectionRange,
    weight: FontSelectionRange,
    italic: bool,
    faces: Vec<usize>,
}

impl CSSSegmentedFontFace {
    fn Group(faces: &[WebFontFace], family: Vec<usize>) -> Vec<Self> {
        let mut groups = Vec::new();
        let mut positions = std::collections::HashMap::new();
        for index in family {
            let face = &faces[index];
            // FontSelectionRange equality compares the two endpoints only.
            let key = (
                face.width.minimum.RawValue(),
                face.width.maximum.RawValue(),
                face.weight.minimum.RawValue(),
                face.weight.maximum.RawValue(),
                face.italic,
            );
            let position = *positions.entry(key).or_insert_with(|| {
                groups.push(Self {
                    width: face.width,
                    weight: face.weight,
                    italic: face.italic,
                    faces: Vec::new(),
                });
                groups.len() - 1
            });
            groups[position].faces.push(index);
        }
        groups
    }
}

#[derive(Default)]
pub(crate) struct WebFontRegistry {
    faces: Vec<WebFontFace>,
    segmented_faces: SegmentedFacesByFamily<CSSSegmentedFontFace>,
    pub requests: Vec<u64>,
}
impl WebFontRegistry {
    pub fn IsEmpty(&self) -> bool {
        self.faces.is_empty()
    }

    pub fn SetFaces(&mut self, faces: Vec<WebFontFace>) -> bool {
        if self.faces == faces {
            return false;
        }
        self.segmented_faces =
            SegmentedFacesByFamily::new(faces.iter().map(|face| face.family.as_str()))
                .Grouped(|family| CSSSegmentedFontFace::Group(&faces, family));
        self.faces = faces;
        true
    }

    pub fn WillUse(
        &mut self,
        description: &FontDescription,
        characters: impl Iterator<Item = u32> + Clone,
        search: WebFontSearch<'_>,
        missing_family: impl Fn(&str, f64, bool) -> bool,
    ) {
        let weight = description.Weight().ToFloat() as f64;
        let italic = description.Style().ToFloat() != 0.;
        let selection = FontSelectionAlgorithm::new(description.Stretch(), weight, italic);
        let mut loading = std::collections::HashSet::new();
        let mut family = description.Family() as *const crate::FontFamily;
        while !family.is_null() {
            let entry = unsafe { &*family };
            let name = entry.FamilyName().Utf8();
            // FontSelectionQueryResult::GetOrCreate (font_face_cache.cc:
            // 227-260) compares capabilities before matching unicode ranges.
            let best = self.segmented_faces.Find(&name).iter().min_by(|a, b| {
                selection
                    .RankRange(a.width, a.weight, a.italic)
                    .partial_cmp(&selection.RankRange(b.width, b.weight, b.italic))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            if let Some(best) = best {
                for character in characters.clone() {
                    // font_fallback_iterator.cc:46-65. The same missing
                    // character must not start multiple pending downloads.
                    if !loading.is_empty() && loading.contains(&character) {
                        continue;
                    }
                    // CSSSegmentedFontFace and FontFaceList::ForEachReverseUntilTrue
                    // (css_segmented_font_face.cc:146-171,293-305).
                    let face = best.faces.iter().rev().map(|&i| &self.faces[i])
                        .find(|face| !face.failed && face.Covers(character));
                    if let Some(face) = face.filter(|f| !f.loaded) {
                        if !self.requests.contains(&face.rule_id) {
                            self.requests.push(face.rule_id);
                        }
                        if matches!(search, WebFontSearch::Through(_)) {
                            loading.insert(character);
                        }
                    }
                }
            }
            family = entry.Next();
            match search {
                WebFontSearch::Primary => {
                    if family.is_null() || best.is_some() || !missing_family(&name, weight, italic)
                    {
                        break;
                    }
                }
                WebFontSearch::Through(Some(last)) if entry.FamilyName() == last => break,
                WebFontSearch::Through(_) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FontFamilyType, FontQueryCollector, SharedFontFamily};
    use foundation::AtomicString;
    fn description(weight: i32) -> FontDescription {
        let mut d = FontDescription::default();
        d.SetFamily(&SharedFontFamily::Create(
            AtomicString::FromUtf8(b"Test"),
            FontFamilyType::kFamilyName,
            None,
        ));
        d.SetWeight(crate::FontSelectionValue::from_int(weight));
        d
    }
    fn face(id: u64, weight: f64, start: u32, end: u32) -> WebFontFace {
        WebFontFace {
            rule_id: id,
            family: "Test".into(),
            weight: FontSelectionRange::single(crate::FontSelectionValue::from_double(weight)),
            width: FontSelectionRange::single(crate::description::kNormalWidthValue),
            italic: false,
            unicode_ranges: vec![FontUnicodeRange { start, end }],
            loaded: false,
            failed: false,
        }
    }
    #[test]
    fn width_selects_the_download_group_before_weight_and_unicode_ranges() {
        let queries = FontQueryCollector::default();
        let mut condensed = face(1, 700., 0x20, 0x7f);
        let width = crate::FontSelectionValue::from_int(75);
        condensed.width = FontSelectionRange::single(width);
        queries.RegisterWebFonts(vec![
            condensed,
            face(2, 700., 0x20, 0x7f),
            face(3, 400., 0x20, 0x7f),
        ]);
        let mut request = description(400);
        request.SetStretch(width);
        queries.RequestWebFonts(&request, &[b'A' as u16], false);
        assert_eq!(queries.DrainWebFontRequests(), vec![1]);
    }

    #[test]
    fn a_weight_range_containing_the_request_wins_before_nearer_single_weights() {
        let queries = FontQueryCollector::default();
        let mut variable = face(1, 300., 0x20, 0x7f);
        variable.weight = FontSelectionRange::new(
            crate::FontSelectionValue::from_int(300),
            crate::FontSelectionValue::from_int(650),
        );
        queries.RegisterWebFonts(vec![face(0, 600., 0x20, 0x7f), variable]);
        queries.RequestWebFonts(&description(625), &[b'A' as u16], false);
        assert_eq!(queries.DrainWebFontRequests(), vec![1]);
    }

    #[test]
    fn text_demand_loads_only_matching_weight_and_unicode_shards() {
        let queries = FontQueryCollector::default();
        queries.RegisterWebFonts(vec![
            face(0, 400., 0x20, 0x7f),
            face(1, 400., 0x4e00, 0x9fff),
            face(2, 700., 0x20, 0x7f),
        ]);
        queries.RequestWebFonts(
            &description(400),
            &"hello".encode_utf16().collect::<Vec<_>>(),
            false,
        );
        assert_eq!(queries.DrainWebFontRequests(), vec![0]);
        queries.RequestWebFonts(
            &description(600),
            &"A中".encode_utf16().collect::<Vec<_>>(),
            false,
        );
        assert_eq!(queries.DrainWebFontRequests(), vec![2]);
        queries.RequestWebFonts(
            &description(400),
            &"中".encode_utf16().collect::<Vec<_>>(),
            false,
        );
        assert_eq!(queries.DrainWebFontRequests(), vec![1]);
    }
    #[test]
    fn overlapping_ranges_use_later_declaration_and_failed_face_falls_back() {
        let queries = FontQueryCollector::default();
        let first = face(0, 400., 0x20, 0x7f);
        let mut later = face(1, 400., 0x20, 0x7f);
        queries.RegisterWebFonts(vec![first.clone(), later.clone()]);
        queries.RequestWebFonts(&description(400), &[65], false);
        assert_eq!(queries.DrainWebFontRequests(), vec![1]);
        later.failed = true;
        queries.RegisterWebFonts(vec![first, later]);
        queries.RequestWebFonts(&description(400), &[65], false);
        assert_eq!(queries.DrainWebFontRequests(), vec![0]);
    }
    #[test]
    fn a_later_web_family_waits_for_the_matching_platform_miss() {
        use crate::system_fonts::SystemFontQuery;
        let queries = FontQueryCollector::default();
        queries.RegisterWebFonts(vec![face(7, 400., 0x20, 0x7f)]);
        let mut d = description(400);
        let web = SharedFontFamily::Create(
            AtomicString::FromUtf8(b"Test"),
            FontFamilyType::kFamilyName,
            None,
        );
        d.SetFamily(&SharedFontFamily::Create(
            AtomicString::FromUtf8(b"Local"),
            FontFamilyType::kFamilyName,
            Some(web),
        ));
        let local = |weight| SystemFontQuery::MatchFamily {
            family: "Local".into(),
            weight,
            italic: false,
            locale: d.LocaleOrDefault().Ascii(),
        };
        queries.RegisterMatches(&local(700.), &[]);
        queries.RequestWebFonts(&d, &[65], false);
        assert!(queries.DrainWebFontRequests().is_empty());
        let revision = queries.BindingRevision();
        queries.RegisterMatches(&local(400.), &[]);
        assert_ne!(queries.BindingRevision(), revision);
        queries.RequestWebFonts(&d, &[65], false);
        assert_eq!(queries.DrainWebFontRequests(), vec![7]);
    }

    #[test]
    fn loaded_faces_and_unused_families_do_not_emit_downloads() {
        let queries = FontQueryCollector::default();
        let mut loaded = face(0, 400., 0x20, 0x7f);
        loaded.loaded = true;
        let mut unused = face(1, 400., 0x20, 0x7f);
        unused.family = "Unused".into();
        queries.RegisterWebFonts(vec![loaded, unused]);
        queries.RequestWebFonts(&description(400), &[65], false);
        assert!(queries.DrainWebFontRequests().is_empty());
    }
}
