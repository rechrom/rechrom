//! Source native LayoutObject virtual dispatch over a borrowed resident view.
//! Source methods are dispatched to their source-named owning modules below.
//! This module supplies the typed native subclass selection and ports.
use super::{
    hit_test_location::HitTestLocation,
    hit_test_phase::HitTestPhase,
    hit_test_result::HitTestResult,
    layout_inline,
};
use foundation::{layout_hit_test::LayoutHitTestKind as Kind, PhysicalOffset};

pub use super::layout_block::NodeAtPoint as BlockNodeAtPoint;
pub use super::layout_replaced::NodeAtPoint as ReplacedNodeAtPoint;
/// A native subclass requires its own owner; absence is never a miss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeHitTestRequiredPort {
    Inline,
    TextControl,
    EmbeddedContent,
    SvgForeignObjectLayer {
        layout_identity: usize,
    },
    /// A real local child exists, but its prepared same-local-root query
    /// owner has not been supplied. This is never the remote/no-frame case.
    LocalChildFrame {
        frame_identity: u64,
    },
    Special(Kind),
    MissingLayoutObject,
    MissingPaintFragment {
        layout_identity: usize,
    },
}
pub type NativeHitTestResult = Result<bool, NativeHitTestRequiredPort>;

// The resident LayoutObject the NodeAtPoint bodies below dispatch on (the
// per-class members of layout_object.h, layout_box.h, layout_inline.h,
// layout_replaced.h, layout_embedded_content.h, layout_text_control.h).
pub use crate::resident::native_dispatch::{ResidentInlineItem, ResidentNativeHitTestSource};

// Source: layout_object.h NodeAtPoint, dispatched to the LayoutObject class.
pub fn NodeAtPoint<'r>(
    source: &ResidentNativeHitTestSource<'_>,
    result: &mut HitTestResult<'r, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    phase: HitTestPhase,
) -> NativeHitTestResult {
    Ok(match source.Kind() {
        Kind::Base | Kind::Hidden => false, // Actual LayoutObject/hidden source bodies.
        Kind::Block => BlockNodeAtPoint(source, result, location, offset, phase),
        Kind::TextControlSingleLine => super::layout_text_control_hit_test::SingleLineNodeAtPoint(
            source.TextControl()?,
            result,
            location,
            offset,
            phase,
        ),
        Kind::TextControlMultiLine => super::layout_text_control_hit_test::MultiLineNodeAtPoint(
            source.TextControl()?,
            result,
            location,
            offset,
            phase,
        ),
        Kind::Inline => layout_inline::NodeAtPoint(source, result, location, offset, phase),
        Kind::Replaced => ReplacedNodeAtPoint(source, result, location, offset, phase)?,
        Kind::EmbeddedContent => super::layout_embedded_content_hit_test::NodeAtPoint(
            source.Embedded()?,
            result,
            location,
            offset,
            phase,
        )?,
        Kind::Image => super::layout_image::NodeAtPoint(source, result, location, offset, phase)?,
        kind => source.SpecialNodeAtPoint(kind, result, location, offset, phase)?,
    })
}
pub fn HitTestAllPhases<'r>(
    source: &ResidentNativeHitTestSource<'_>,
    result: &mut HitTestResult<'r, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
) -> NativeHitTestResult {
    if matches!(
        source.Kind(),
        Kind::Block
            | Kind::Replaced
            | Kind::Image
            | Kind::EmbeddedContent
            | Kind::SvgRoot
            | Kind::TextControlSingleLine
            | Kind::TextControlMultiLine
    ) {
        super::layout_box_hit_test::HitTestAllPhases(source, result, location, offset)
    } else {
        super::layout_object::HitTestAllPhases(source, result, location, offset)
    }
}
