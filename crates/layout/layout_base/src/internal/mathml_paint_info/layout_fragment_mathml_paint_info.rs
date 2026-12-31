//! Fragment-owned retained MathML paint payload.

use font_engine::shaping::ShapeResultView;
use foundation::{LayoutUnit, Member, Visitor};
use layout_geometry::geometry::box_strut::BoxStrut;

pub struct MathMLPaintInfo {
    pub operator_character: u16,
    pub operator_shape_result_view: Member<ShapeResultView>,
    pub operator_inline_size: LayoutUnit,
    pub operator_ascent: LayoutUnit,
    pub operator_descent: LayoutUnit,
    pub radical_base_margins: BoxStrut,
    pub radical_operator_inline_offset: Option<LayoutUnit>,
}

#[allow(non_snake_case)]
impl MathMLPaintInfo {
    pub const NON_CHARACTER: u16 = 0xFFFF;

    pub fn new(
        operator_character: u16,
        operator_shape_result_view: *const ShapeResultView,
        operator_inline_size: LayoutUnit,
        operator_ascent: LayoutUnit,
        operator_descent: LayoutUnit,
        radical_base_margins: BoxStrut,
        radical_operator_inline_offset: Option<LayoutUnit>,
    ) -> Self {
        Self {
            operator_character,
            operator_shape_result_view: Member::from_ptr(
                operator_shape_result_view as *mut ShapeResultView,
            ),
            operator_inline_size,
            operator_ascent,
            operator_descent,
            radical_base_margins,
            radical_operator_inline_offset,
        }
    }

    pub fn new_without_radical(
        operator_character: u16,
        operator_shape_result_view: *const ShapeResultView,
        operator_inline_size: LayoutUnit,
        operator_ascent: LayoutUnit,
        operator_descent: LayoutUnit,
    ) -> Self {
        Self::new(
            operator_character,
            operator_shape_result_view,
            operator_inline_size,
            operator_ascent,
            operator_descent,
            BoxStrut::default(),
            None,
        )
    }

    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.operator_shape_result_view);
    }

    pub fn IsRadicalOperator(&self) -> bool {
        self.radical_operator_inline_offset.is_some()
    }
}

struct MathItalicCorrectionResult(foundation::LayoutUnit);
impl foundation::Traceable for MathItalicCorrectionResult {
    fn Trace(&self, _: &mut foundation::Visitor<'_>) {}
}
impl crate::algorithm_data::ILayoutAlgorithmData for MathItalicCorrectionResult {
    fn SimplifiedLayoutReuse(&self) -> crate::algorithm_data::SimplifiedLayoutReuse {
        crate::algorithm_data::SimplifiedLayoutReuse::Discard
    }
}
impl crate::box_fragment_builder::BoxFragmentBuilder {
    pub fn SetMathItalicCorrection(&mut self, value: foundation::LayoutUnit) {
        let payload = if value == foundation::LayoutUnit::default() {
            Default::default()
        } else {
            let data = foundation::MakeGarbageCollected(MathItalicCorrectionResult(value));
            unsafe { crate::algorithm_data::LayoutAlgorithmData::FromHeap(data) }
        };
        self.SetAlgorithmData(payload);
    }
}
impl crate::layout_result::LayoutResult {
    pub fn MathItalicCorrection(&self) -> foundation::LayoutUnit {
        self.AlgorithmDataAs::<MathItalicCorrectionResult>()
            .map_or(foundation::LayoutUnit::default(), |data| data.0)
    }
}
