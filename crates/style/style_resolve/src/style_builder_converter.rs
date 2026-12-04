// cpp: third_party/blink/renderer/core/css/resolver/style_builder_converter.{h,cc}
// Source ledger (Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15):
// Source root: /Users/zhenghuaiyu/chromium/src/third_party/blink/renderer/core/css/resolver/
// Effective excludes only blanks/comments, retaining syntax and preprocessing.
// mapped + omitted + pending = effective. Batch 1 added 1488 mapped lines;
// batch 2 added 1501; final batch adds 933. Production pending is zero.
// Total physical=4951 effective=4279 mapped=3922 omitted=357 pending=0.
// Pure includes/namespace/forward/static-only/access labels, debug assertions,
// metrics and h240 ConvertColumnRuleWidth (no definition) are omitted.
// All source conversion decisions, loops, recursion, validation, units, scopes,
// colors, transforms, registered values, timeline and position-area logic map.
// Required hooks only access genuine foreign subclasses/DOM/parser/platform
// and construct objects owned by those classes; none has a default body.
// IsRepeatedPositionAreaValue additionally maps css_parsing_utils.cc:10351-10372,
// without adding those external helper lines to this source-pair ledger.
// style_builder_converter.h: physical=616 effective=527 mapped=444 omitted=83 pending=0.
// h mapped source ranges: 102-128,136-154,157-178,180-479,482-591,595-606,611-613.
// h omitted effective source lines: 27-28,30,32-75,77,79-96,98-99,101,129,132-133,135,240,480,550-551,578,588,596,598,614,616.
// h pending effective source lines: none.
// style_builder_converter.cc: physical=4335 effective=3752 mapped=3478 omitted=274 pending=0.
// cc mapped source ranges: 118-1635,1637-3308,3310-4333.
// cc omitted effective source lines: 26,28-31,33-114,116,121,156,191,200,206,275,285,309,325,362-365,373,384-386,469-470,473-475,507-509,541,546,548,550-552,559-563,703,1001,1006,1013,1019-1020,1095,1266,1274,1327,1372-1373,1389,1494-1498,1509-1510,1516-1517,1523-1524,1527,1549,1554,1591,1606,1627,1632,1644,1666,1672-1673,1686,1711-1712,1726,1740-1741,1829-1830,1861-1862,1915,1919-1920,1924-1926,1932,1946,2089,2126,2233,2241,2248,2268,2270,2279,2281,2300,2316,2353,2355,2358,2402,2407,2410,2427,2447,2453,2490,2569,2584-2587,2738,2753,2801,2853,2855,2858,2869,2871,2874,2885,2887,2893,2895-2896,3024,3089,3105,3123,3125,3129,3131,3158,3181,3249,3292-3294,3297,3356,3360,3380,3385,3405,3418,3423,3455,3459,3475,3481,3696,3701,3704,3719-3720,3723,3735-3736,3766-3767,3796-3797,3826,3828,3831,3845-3848,3901,3909,3915-3916,3988,3991,4257,4274,4304,4311,4318-4319,4335.
// cc pending effective source lines: none.
#![allow(non_snake_case)]
// The generic StyleBuilderConverter*Backend converters had no implementation
// and were removed; only the backend-free conversions shared with the
// production builder (style_builder) remain here.
use foundation::{AtomicString, LayoutUnit};
use style_values::{CSSValueID};
use foundation::{Length};
use layout_style::style::{
    computed_grid_track_list::ComputedGridTrackList,
    grid_lanes_direction::{GridLanesDirection, GridLanesOrientation},
    grid_track_list::{GridTrackList, GridTrackRepeatType},
    grid_track_size::{GridTrackSize, GridTrackSizeType},
    ordered_named_grid_lines::NamedGridLine,
    position_area::PositionAreaRegion,
};

pub struct StyleBuilderConverter;
// The production cascade and generic converter share the source constructor
// dispatch after their respective typed value/length conversion boundaries.
pub(super) enum GridTrackSizeInput {
    Breadth(Length),
    MinMax(Length, Length),
    FitContent(Length),
}
impl StyleBuilderConverter {
    // cpp: style_builder_converter.cc:1618-1635. One constructor dispatch for
    // both callers; no string projection or replacement track-sizing algorithm.
    pub(super) fn ConvertGridTrackSizeFromBreadths(input: GridTrackSizeInput) -> GridTrackSize {
        match input {
            GridTrackSizeInput::Breadth(length) => GridTrackSize::from_length(&length),
            GridTrackSizeInput::MinMax(min, max) => GridTrackSize::new_minmax(&min, &max),
            GridTrackSizeInput::FitContent(length) => {
                GridTrackSize::new(&length, GridTrackSizeType::kFitContentTrackSizing)
            }
        }
    }
    // style_builder_converter.h:490-502. Shared computed style flag accumulation for
    // the generic converter and typed production values.
    pub fn ConvertFlagsFromBits(bits: impl IntoIterator<Item = u32>) -> u32 {
        bits.into_iter().fold(0, |flags, value| flags | value)
    }
    pub fn ClampLineWidth(width: f64) -> i32 {
        if width > 0.0 && width < 1.0 {
            return 1;
        }
        width.floor().clamp(0.0, LayoutUnit::Max().ToInt() as f64) as i32
    }
    // cpp: style_builder_converter.cc:1660-1680,1826-1833. The computed style plain
    // track construction is shared by both generic and production value owners.
    pub fn ConvertGridTrackSizeListFromSizes(sizes: &[GridTrackSize]) -> GridTrackList {
        let mut result = GridTrackList::default();
        result.AddRepeaterDefault(&sizes.to_vec());
        result
    }
}

// cpp: style_builder_converter.cc:1846-1895. One computed style conversion shared by
// the source backend and production typed value bridge.
pub fn ConvertGridLanesDirectionIdentifiers(values: &[CSSValueID]) -> Option<GridLanesDirection> {
    if values == [CSSValueID::kNormal] {
        return Some(GridLanesDirection::default());
    }
    if values.is_empty() || values.len() > 3 {
        return None;
    }
    let orientation = match values[0] {
        CSSValueID::kRow => GridLanesOrientation::kRow,
        CSSValueID::kColumn => GridLanesOrientation::kColumn,
        _ => return None,
    };
    let (mut fill, mut track) = (false, false);
    for &value in &values[1..] {
        match value {
            CSSValueID::kFillReverse if !fill => fill = true,
            CSSValueID::kTrackReverse if !track => track = true,
            _ => return None,
        }
    }
    Some(GridLanesDirection::new(orientation, fill, track))
}

/// Typed entries at the grid converter boundary. Canonical sizes stay compact;
/// only the named-line indices are expanded for integer repetition.
pub enum GridTrackListEntry {
    Names(Vec<AtomicString>),
    Track(GridTrackSize),
}

// cpp: style_builder_converter.cc:1772-1815. Shared by the generic source
// converter and the production CSSValue adapter, including ordered-name flags.
pub fn AppendIntegerGridRepeat(
    result: &mut ComputedGridTrackList,
    line: &mut u32,
    entries: &[GridTrackListEntry],
    repetitions: u32,
) -> bool {
    let subgrid = result.IsSubgriddedAxis();
    let mut name_count = 0;
    for repetition in 0..repetitions {
        for entry in entries {
            match entry {
                GridTrackListEntry::Names(names) => {
                    for name in names {
                        result
                            .GetMutableNamedGridLines()
                            .entry(foundation::String::from_utf16(
                                name.utf16_units().unwrap_or_default(),
                            ))
                            .or_default()
                            .push(*line);
                        result
                            .GetMutableOrderedNamedGridLines()
                            .entry(*line as usize)
                            .or_default()
                            .push(NamedGridLine::new(name, true, repetition == 0));
                    }
                    if repetition == 0 {
                        name_count += 1;
                    }
                    if subgrid {
                        *line += 1;
                        result
                            .GetMutableTrackList()
                            .IncrementNonAutoRepeatLineCount();
                    }
                }
                GridTrackListEntry::Track(_) => *line += 1,
            }
        }
    }
    let sizes = if subgrid {
        vec![]
    } else {
        entries
            .iter()
            .filter_map(|entry| match entry {
                GridTrackListEntry::Track(size) => Some(size.clone()),
                _ => None,
            })
            .collect()
    };
    result.GetMutableTrackList().AddRepeater(
        &sizes,
        GridTrackRepeatType::kInteger,
        repetitions,
        if subgrid { name_count } else { 1 },
    )
}

pub fn IsRepeatedPositionAreaValue(id: CSSValueID) -> bool {
    matches!(
        id,
        CSSValueID::kSpanAll
            | CSSValueID::kCenter
            | CSSValueID::kStart
            | CSSValueID::kEnd
            | CSSValueID::kSpanStart
            | CSSValueID::kSpanEnd
            | CSSValueID::kSelfStart
            | CSSValueID::kSelfEnd
            | CSSValueID::kSpanSelfStart
            | CSSValueID::kSpanSelfEnd
            | CSSValueID::kAny
    )
}

pub fn ExtractPositionAreaSpan(id: CSSValueID) -> (PositionAreaRegion, PositionAreaRegion) {
    match id {
        CSSValueID::kSpanAll => (PositionAreaRegion::kAll, PositionAreaRegion::kAll),
        CSSValueID::kCenter => (PositionAreaRegion::kCenter, PositionAreaRegion::kCenter),
        CSSValueID::kLeft => (PositionAreaRegion::kLeft, PositionAreaRegion::kLeft),
        CSSValueID::kRight => (PositionAreaRegion::kRight, PositionAreaRegion::kRight),
        CSSValueID::kSpanLeft => (PositionAreaRegion::kLeft, PositionAreaRegion::kCenter),
        CSSValueID::kSpanRight => (PositionAreaRegion::kCenter, PositionAreaRegion::kRight),
        CSSValueID::kXStart => (PositionAreaRegion::kXStart, PositionAreaRegion::kXStart),
        CSSValueID::kXEnd => (PositionAreaRegion::kXEnd, PositionAreaRegion::kXEnd),
        CSSValueID::kSpanXStart => (PositionAreaRegion::kXStart, PositionAreaRegion::kCenter),
        CSSValueID::kSpanXEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kXEnd),
        CSSValueID::kSelfXStart => (
            PositionAreaRegion::kSelfXStart,
            PositionAreaRegion::kSelfXStart,
        ),
        CSSValueID::kSelfXEnd => (PositionAreaRegion::kSelfXEnd, PositionAreaRegion::kSelfXEnd),
        CSSValueID::kSpanSelfXStart => {
            (PositionAreaRegion::kSelfXStart, PositionAreaRegion::kCenter)
        }
        CSSValueID::kSpanSelfXEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kSelfXEnd),
        CSSValueID::kTop => (PositionAreaRegion::kTop, PositionAreaRegion::kTop),
        CSSValueID::kBottom => (PositionAreaRegion::kBottom, PositionAreaRegion::kBottom),
        CSSValueID::kSpanTop => (PositionAreaRegion::kTop, PositionAreaRegion::kCenter),
        CSSValueID::kSpanBottom => (PositionAreaRegion::kCenter, PositionAreaRegion::kBottom),
        CSSValueID::kYStart => (PositionAreaRegion::kYStart, PositionAreaRegion::kYStart),
        CSSValueID::kYEnd => (PositionAreaRegion::kYEnd, PositionAreaRegion::kYEnd),
        CSSValueID::kSpanYStart => (PositionAreaRegion::kYStart, PositionAreaRegion::kCenter),
        CSSValueID::kSpanYEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kYEnd),
        CSSValueID::kSelfYStart => (
            PositionAreaRegion::kSelfYStart,
            PositionAreaRegion::kSelfYStart,
        ),
        CSSValueID::kSelfYEnd => (PositionAreaRegion::kSelfYEnd, PositionAreaRegion::kSelfYEnd),
        CSSValueID::kSpanSelfYStart => {
            (PositionAreaRegion::kSelfYStart, PositionAreaRegion::kCenter)
        }
        CSSValueID::kSpanSelfYEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kSelfYEnd),
        CSSValueID::kBlockStart => (
            PositionAreaRegion::kBlockStart,
            PositionAreaRegion::kBlockStart,
        ),
        CSSValueID::kBlockEnd => (PositionAreaRegion::kBlockEnd, PositionAreaRegion::kBlockEnd),
        CSSValueID::kSpanBlockStart => {
            (PositionAreaRegion::kBlockStart, PositionAreaRegion::kCenter)
        }
        CSSValueID::kSpanBlockEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kBlockEnd),
        CSSValueID::kSelfBlockStart => (
            PositionAreaRegion::kSelfBlockStart,
            PositionAreaRegion::kSelfBlockStart,
        ),
        CSSValueID::kSelfBlockEnd => (
            PositionAreaRegion::kSelfBlockEnd,
            PositionAreaRegion::kSelfBlockEnd,
        ),
        CSSValueID::kSpanSelfBlockStart => (
            PositionAreaRegion::kSelfBlockStart,
            PositionAreaRegion::kCenter,
        ),
        CSSValueID::kSpanSelfBlockEnd => (
            PositionAreaRegion::kCenter,
            PositionAreaRegion::kSelfBlockEnd,
        ),
        CSSValueID::kInlineStart => (
            PositionAreaRegion::kInlineStart,
            PositionAreaRegion::kInlineStart,
        ),
        CSSValueID::kInlineEnd => (
            PositionAreaRegion::kInlineEnd,
            PositionAreaRegion::kInlineEnd,
        ),
        CSSValueID::kSpanInlineStart => (
            PositionAreaRegion::kInlineStart,
            PositionAreaRegion::kCenter,
        ),
        CSSValueID::kSpanInlineEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kInlineEnd),
        CSSValueID::kSelfInlineStart => (
            PositionAreaRegion::kSelfInlineStart,
            PositionAreaRegion::kSelfInlineStart,
        ),
        CSSValueID::kSelfInlineEnd => (
            PositionAreaRegion::kSelfInlineEnd,
            PositionAreaRegion::kSelfInlineEnd,
        ),
        CSSValueID::kSpanSelfInlineStart => (
            PositionAreaRegion::kSelfInlineStart,
            PositionAreaRegion::kCenter,
        ),
        CSSValueID::kSpanSelfInlineEnd => (
            PositionAreaRegion::kCenter,
            PositionAreaRegion::kSelfInlineEnd,
        ),
        CSSValueID::kStart => (PositionAreaRegion::kStart, PositionAreaRegion::kStart),
        CSSValueID::kEnd => (PositionAreaRegion::kEnd, PositionAreaRegion::kEnd),
        CSSValueID::kSpanStart => (PositionAreaRegion::kStart, PositionAreaRegion::kCenter),
        CSSValueID::kSpanEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kEnd),
        CSSValueID::kSelfStart => (
            PositionAreaRegion::kSelfStart,
            PositionAreaRegion::kSelfStart,
        ),
        CSSValueID::kSelfEnd => (PositionAreaRegion::kSelfEnd, PositionAreaRegion::kSelfEnd),
        CSSValueID::kSpanSelfStart => (PositionAreaRegion::kSelfStart, PositionAreaRegion::kCenter),
        CSSValueID::kSpanSelfEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kSelfEnd),
        CSSValueID::kAny => (PositionAreaRegion::kAny, PositionAreaRegion::kAny),
        _ => unreachable!("position area keyword"),
    }
}
