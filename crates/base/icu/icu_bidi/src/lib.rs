#![allow(non_snake_case, clippy::missing_safety_doc)]

//! ICU4C ubidi.h paragraph levels and visual reordering over UTF-16.
//! Callers that only need a character's direction use icu_text.

use icu_properties::{props::BidiClass, CodePointMapData};
use icu_text::ustring::{self, U_ILLEGAL_ARGUMENT_ERROR};
use unicode_bidi::{utf16, Level};

const UBIDI_DEFAULT_LTR: u8 = 0xFE;
const UBIDI_DEFAULT_RTL: u8 = 0xFF;
const UBIDI_LTR: i32 = 0;
const UBIDI_RTL: i32 = 1;
const UBIDI_MIXED: i32 = 2;

/// A paragraph object after `ubidi_setPara`: per-code-unit embedding levels
/// with rule L1 applied, as ICU leaves them for `ubidi_getLogicalRun`.
#[derive(Default)]
pub struct UBidi {
    levels: Vec<u8>,
    para_level: u8,
    direction: i32,
}

pub unsafe fn ubidi_open() -> *mut UBidi {
    Box::into_raw(Box::default())
}

pub unsafe fn ubidi_close(bidi: *mut UBidi) {
    if !bidi.is_null() {
        drop(Box::from_raw(bidi));
    }
}

/// Rule P2/P3 over the first paragraph, skipping isolate content.
fn first_strong_is_rtl(text: &[u16]) -> Option<bool> {
    let classes = CodePointMapData::<BidiClass>::new();
    let mut isolate_depth = 0usize;
    for (_, code_point) in ustring::code_points(text) {
        match classes.get32(code_point) {
            BidiClass::ParagraphSeparator => return None,
            BidiClass::LeftToRightIsolate
            | BidiClass::RightToLeftIsolate
            | BidiClass::FirstStrongIsolate => isolate_depth += 1,
            BidiClass::PopDirectionalIsolate => isolate_depth = isolate_depth.saturating_sub(1),
            BidiClass::LeftToRight if isolate_depth == 0 => return Some(false),
            BidiClass::RightToLeft | BidiClass::ArabicLetter if isolate_depth == 0 => {
                return Some(true)
            }
            _ => {}
        }
    }
    None
}

pub unsafe fn ubidi_setPara(
    bidi: *mut UBidi,
    text: *const u16,
    length: i32,
    para_level: u8,
    embedding_levels: *mut u8,
    error: *mut i32,
) {
    if ustring::failed(error) {
        return;
    }
    let (Some(bidi), Some(text)) = (bidi.as_mut(), ustring::input(text, length)) else {
        ustring::set_error(error, U_ILLEGAL_ARGUMENT_ERROR);
        return;
    };
    assert!(embedding_levels.is_null(), "explicit embedding levels are not supported");
    let default_level = match para_level {
        UBIDI_DEFAULT_LTR => None,
        UBIDI_DEFAULT_RTL => Some(Level::new(u8::from(first_strong_is_rtl(text).unwrap_or(true))).unwrap()),
        level => match Level::new(level) {
            Ok(level) => Some(level),
            Err(_) => {
                ustring::set_error(error, U_ILLEGAL_ARGUMENT_ERROR);
                return;
            }
        },
    };
    let info = utf16::BidiInfo::new(text, default_level);
    let mut levels = Vec::with_capacity(text.len());
    for paragraph in &info.paragraphs {
        let reordered = info.reordered_levels(paragraph, paragraph.range.clone());
        levels.extend(
            reordered[paragraph.range.clone()]
                .iter()
                .map(|level| level.number()),
        );
    }
    bidi.para_level = info.paragraphs.first().map_or_else(
        || default_level.map_or(0, |level| level.number()),
        |paragraph| paragraph.level.number(),
    );
    bidi.direction = if levels.iter().all(|level| level % 2 == 0) {
        if levels.is_empty() && bidi.para_level % 2 == 1 {
            UBIDI_RTL
        } else {
            UBIDI_LTR
        }
    } else if levels.iter().all(|level| level % 2 == 1) {
        UBIDI_RTL
    } else {
        UBIDI_MIXED
    };
    bidi.levels = levels;
}

pub unsafe fn ubidi_getDirection(bidi: *const UBidi) -> i32 {
    bidi.as_ref().map_or(UBIDI_LTR, |bidi| bidi.direction)
}

pub unsafe fn ubidi_getParaLevel(bidi: *const UBidi) -> u8 {
    bidi.as_ref().map_or(0, |bidi| bidi.para_level)
}

pub unsafe fn ubidi_getLogicalRun(bidi: *const UBidi, start: i32, end: *mut i32, level: *mut u8) {
    let Some(bidi) = bidi.as_ref() else {
        return;
    };
    let Ok(start) = usize::try_from(start) else {
        return;
    };
    if start >= bidi.levels.len() {
        return;
    }
    let run_level = bidi.levels[start];
    let run_end = bidi.levels[start..]
        .iter()
        .position(|value| *value != run_level)
        .map_or(bidi.levels.len(), |offset| start + offset);
    if !end.is_null() {
        *end = run_end as i32;
    }
    if !level.is_null() {
        *level = run_level;
    }
}

/// `ubidi_reorderVisual`: rule L2 over explicit levels; `indices[visual]` is
/// the logical index.
pub unsafe fn ubidi_reorderVisual(levels: *const u8, length: i32, indices: *mut i32) {
    if levels.is_null() || indices.is_null() || length <= 0 {
        return;
    }
    let levels = std::slice::from_raw_parts(levels, length as usize);
    let mut map: Vec<i32> = (0..length).collect();
    let highest = levels.iter().copied().max().unwrap_or(0);
    let lowest_odd = levels.iter().copied().filter(|level| level % 2 == 1).min();
    if let Some(lowest_odd) = lowest_odd {
        let mut level = highest;
        while level >= lowest_odd {
            let mut index = 0;
            while index < levels.len() {
                if levels[map[index] as usize] >= level {
                    let start = index;
                    while index < levels.len() && levels[map[index] as usize] >= level {
                        index += 1;
                    }
                    map[start..index].reverse();
                } else {
                    index += 1;
                }
            }
            level -= 1;
        }
    }
    std::ptr::copy_nonoverlapping(map.as_ptr(), indices, map.len());
}
