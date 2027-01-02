// third_party/blink/renderer/platform/fonts/shaping/case_mapping_harfbuzz_buffer_filler.cc:24-98
use crate::fonts::opentype::open_type_caps_support::CaseMapIntend;
use icu_text::case_map::CaseMap;
use std::cell::OnceCell;

// Share a length-preserving mapping across runs of the same segment. The
// original UTF-16 indices remain valid, including for surrounding context.
#[derive(Default)]
pub(super) struct CaseMappingHarfBuzzBufferFiller {
    upper: OnceCell<Mapping>,
    lower: OnceCell<Mapping>,
}

pub(super) enum Mapping {
    SameLength(Vec<u16>),
    Slow(CaseMap, CaseMapIntend),
}

impl CaseMappingHarfBuzzBufferFiller {
    pub(super) fn ForRun(
        &self,
        intent: CaseMapIntend,
        locale: &str,
        text: &[u16],
    ) -> Option<&Mapping> {
        let slot = match intent {
            CaseMapIntend::Keep => return None,
            CaseMapIntend::Upper => &self.upper,
            CaseMapIntend::Lower => &self.lower,
        };
        Some(slot.get_or_init(|| {
            let mapper = CaseMap::new(locale);
            let mapped = Map(&mapper, intent, text);
            if mapped.len() == text.len() {
                Mapping::SameLength(mapped)
            } else {
                Mapping::Slow(mapper, intent)
            }
        }))
    }
}

fn Map(mapper: &CaseMap, intent: CaseMapIntend, text: &[u16]) -> Vec<u16> {
    match intent {
        CaseMapIntend::Upper => mapper.to_upper(text),
        CaseMapIntend::Lower => mapper.to_lower(text),
        CaseMapIntend::Keep => unreachable!(),
    }
}

// FillSlowCase. Only map scalars in the range; pre/post context stays in
// the original case. All scalars of an expansion share the source cluster.
pub(super) fn FillSlowCase(
    mapper: &CaseMap,
    intent: CaseMapIntend,
    scalar: &[u16],
    cluster: u32,
    units: &mut Vec<u16>,
    indices: &mut Vec<u32>,
) {
    units.extend(Map(mapper, intent, scalar));
    indices.resize(units.len(), cluster);
}
