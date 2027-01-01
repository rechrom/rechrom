pub mod anchor_specifier_value;
pub mod timeline_inset;
pub use timeline_inset::TimelineInset;

// cpp: bindings/core/v8/v8_timeline_range.h:27; animation/timeline_offset.h:22-46.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimelineNamedRange {
    kNone,
    kCover,
    kContain,
    kEntry,
    kEntryCrossing,
    kExit,
    kExitCrossing,
    kScroll,
}

// cpp: core/style/computed_style_constants.h:558-559
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[allow(non_camel_case_types)]
pub enum TimelineAxis {
    kBlock,
    kInline,
    kX,
    kY,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[allow(non_camel_case_types)]
pub enum TimelineScroller {
    kNearest,
    kRoot,
    kSelf,
}
