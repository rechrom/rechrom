pub mod anchor_specifier_value;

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
