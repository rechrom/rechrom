#![allow(non_snake_case)]
use foundation::{kIndefiniteSize, IsHorizontalWritingMode, IsParallelWritingMode, LayoutUnit, WritingDirectionMode};
use style_values::{EBoxSizing, EVisibility};
use layout_base::internal::{
    block_node::BlockNode,
    constraint_space::LayoutResultCacheSlot,
    constraint_space_builder::ConstraintSpaceBuilder,
    layout_input_node::{LayoutInputNode, MinMaxSizesFloatInput},
    length_utils::SizeType,
    min_max_sizes::MinMaxSizes,
    table_layout_algorithm_types::*,
};
use layout_geometry::geometry::{box_strut::BoxStrut, logical_size::LogicalSize};
use layout_style::style::computed_style::ComputedStyle;

// cpp: layoutng_table/table_layout_algorithm_types.cc:25-80
fn InlineSizesFromStyle(
    style: &ComputedStyle,
    inline_border_padding: LayoutUnit,
    is_parallel: bool,
) -> (
    Option<LayoutUnit>,
    Option<LayoutUnit>,
    Option<LayoutUnit>,
    Option<f32>,
) {
    let length = if is_parallel {
        style.LogicalWidth()
    } else {
        style.LogicalHeight()
    };
    let min_length = if is_parallel {
        style.LogicalMinWidth()
    } else {
        style.LogicalMinHeight()
    };
    let max_length = if is_parallel {
        style.LogicalMaxWidth()
    } else {
        style.LogicalMaxHeight()
    };
    let convert = |v: f32| {
        let v = LayoutUnit::from_f32(v);
        if style.BoxSizing() == EBoxSizing::kContentBox {
            v + inline_border_padding
        } else {
            v.max(inline_border_padding)
        }
    };
    let inline_size = length.IsFixed().then(|| convert(length.Pixels()));
    let min_inline_size = min_length.IsFixed().then(|| convert(min_length.Pixels()));
    let mut max_inline_size = max_length.IsFixed().then(|| convert(max_length.Pixels()));
    if let (Some(min), Some(max)) = (min_inline_size, max_inline_size) {
        max_inline_size = Some(max.max(min));
    }
    let mut percentage_inline_size = None;
    if length.IsPercent() {
        percentage_inline_size = Some(length.PercentValue());
    } else if length.IsCalculated() && !length.GetCalculationValue().IsExpression() {
        let v = length.GetPixelsAndPercent();
        if v.pixels == 0.0 {
            percentage_inline_size = Some(v.percent);
        }
    }
    if let Some(percent) = percentage_inline_size {
        if max_length.IsPercent() {
            let max = max_length.PercentValue();
            percentage_inline_size = Some(if max < percent { max } else { percent });
        }
    }
    if let (Some(min), Some(max)) = (min_inline_size, max_inline_size) {
        debug_assert!(max >= min);
    }
    (
        inline_size,
        min_inline_size,
        max_inline_size,
        percentage_inline_size,
    )
}

// cpp: layoutng_table/table_layout_algorithm_types.cc:86-122
pub fn TableTypesCreateColumnFromTable(
    style: &ComputedStyle,
    default_inline_size: Option<LayoutUnit>,
    is_table_fixed: bool,
) -> Column {
    let (inline_size, min_inline_size, _, mut percent) =
        InlineSizesFromStyle(style, LayoutUnit::default(), true);
    let mut inline_size = inline_size.or(default_inline_size);
    if let (Some(min), Some(size)) = (min_inline_size, inline_size) {
        inline_size = Some(size.max(min));
    }
    let is_constrained = inline_size.is_some();
    if percent == Some(0.0) {
        percent = None;
    }
    let is_collapsed = style.Visibility() == EVisibility::kCollapse;
    let is_mergeable = !is_table_fixed
        && inline_size.unwrap_or_default() == LayoutUnit::default()
        && percent.unwrap_or(0.0) == 0.0;
    Column::new(
        Some(min_inline_size.unwrap_or_default()),
        inline_size,
        percent,
        LayoutUnit::default(),
        is_constrained,
        is_collapsed,
        is_table_fixed,
        is_mergeable,
    )
}

// cpp: layoutng_table/table_layout_algorithm_types.cc:128-213
pub fn TableTypesCreateCellInlineConstraintFromTable(
    node: &BlockNode,
    table_writing_direction: WritingDirectionMode,
    is_fixed_layout: bool,
    cell_border: &BoxStrut,
    cell_padding: &BoxStrut,
) -> CellInlineConstraint {
    let style = node.Style();
    let table_writing_mode = table_writing_direction.GetWritingMode();
    let is_parallel = IsParallelWritingMode(table_writing_mode, style.GetWritingMode());
    let mut cached_min_max_sizes: Option<MinMaxSizes> = None;
    let mut min_max_sizes = || {
        if cached_min_max_sizes.is_none() {
            let cell_writing_direction = style.GetWritingDirection();
            let mut builder = ConstraintSpaceBuilder::new_without_parent_space(
                table_writing_mode,
                cell_writing_direction,
                true,
                true,
                false,
            );
            builder.SetTableCellBorders(
                cell_border,
                cell_writing_direction,
                table_writing_direction,
            );
            builder.SetIsTableCell(true);
            builder.SetCacheSlot(LayoutResultCacheSlot::kMeasure);
            if !is_parallel {
                let icb = node.InitialContainingBlockSize();
                builder.SetOrthogonalFallbackInlineSize(
                    if IsHorizontalWritingMode(table_writing_mode) {
                        icb.height
                    } else {
                        icb.width
                    },
                );
            }
            builder.SetAvailableSize(LogicalSize::new(kIndefiniteSize, kIndefiniteSize));
            cached_min_max_sizes = Some(
                node.ComputeMinMaxSizes(
                    table_writing_mode,
                    SizeType::kIntrinsic,
                    &builder.ToConstraintSpace(),
                    MinMaxSizesFloatInput::default(),
                )
                .sizes,
            );
        }
        cached_min_max_sizes.unwrap()
    };
    let border_padding = (*cell_border + *cell_padding).InlineSum();
    let (css_size, css_min, css_max, css_percent) =
        InlineSizesFromStyle(style, border_padding, is_parallel);
    let mut resolved_min = LayoutUnit::default();
    if !is_fixed_layout {
        resolved_min = min_max_sizes().min_size.max(css_min.unwrap_or_default());
        // To<Element>(node.GetDOMNode())->FastHasAttribute(kNowrapAttr).
        let has_nowrap = unsafe { &*node.GetLayoutBox() }
            .GetNode()
            .is_some_and(|dom| dom.IsElementNode() && dom.FastHasAttribute("nowrap"));
        if let Some(size) = css_size {
            if unsafe { &*node.GetLayoutBox() }.InQuirksModeForLayout() && has_nowrap {
                resolved_min = resolved_min.max(size);
            }
        }
    }
    // C++ value_or evaluates its argument even when css_size is present.
    let mut content_max = css_size.unwrap_or(min_max_sizes().max_size);
    if let Some(max) = css_max {
        content_max = content_max.min(max);
        resolved_min = resolved_min.min(max);
    }
    let resolved_max = resolved_min.max(content_max);
    let percent_border_padding =
        if is_fixed_layout && css_percent.is_some() && style.BoxSizing() == EBoxSizing::kContentBox
        {
            border_padding
        } else {
            LayoutUnit::default()
        };
    debug_assert!(resolved_min <= resolved_max);
    debug_assert!(resolved_max >= percent_border_padding);
    CellInlineConstraint {
        min_inline_size: resolved_min,
        max_inline_size: resolved_max,
        percent: css_percent,
        percent_border_padding,
        is_constrained: css_size.is_some(),
    }
}

// cpp: layoutng_table/table_layout_algorithm_types.cc:215-236
pub fn TableTypesCreateSectionFromTable(
    node: &LayoutInputNode,
    start_row: u32,
    row_count: u32,
    block_size: LayoutUnit,
    treat_as_tbody: bool,
) -> Section {
    let size = node.Style().LogicalHeight();
    Section {
        start_row,
        row_count,
        block_size,
        percent: size.IsPercent().then(|| size.PercentValue()),
        is_constrained: size.IsFixed() || size.IsPercent(),
        is_tbody: treat_as_tbody,
        needs_redistribution: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use foundation::{LayoutHeapScope, WritingMode};
use foundation::{CalculationValue, Length, LengthValueRange, PixelsAndPercent};
    use layout_style::style::computed_style::ComputedStyleBuilder;
    fn unit(s: &str) -> Option<LayoutUnit> {
        if s == "none" {
            None
        } else {
            Some(LayoutUnit::from_f64(s.parse().unwrap()))
        }
    }
    fn percent(s: &str) -> Option<f32> {
        if s == "none" {
            None
        } else {
            Some(s.parse().unwrap())
        }
    }
    fn length(s: &str) -> Length {
        if s == "auto" {
            return Length::default();
        }
        if s == "none" {
            return Length::None();
        }
        let mut fields = s.split(':');
        match fields.next().unwrap() {
            "f" => Length::Fixed(fields.next().unwrap().parse::<f64>().unwrap()),
            "p" => Length::Percent(fields.next().unwrap().parse::<f64>().unwrap()),
            "c" => Length::from_calculation_value(CalculationValue::new(
                PixelsAndPercent::new(
                    fields.next().unwrap().parse().unwrap(),
                    fields.next().unwrap().parse().unwrap(),
                    true,
                    true,
                ),
                LengthValueRange::kAll,
            )),
            _ => panic!("unknown frozen length"),
        }
    }
    fn dump_column(c: &Column) -> Vec<Option<f64>> {
        vec![
            c.min_inline_size.map(|v| v.ToDouble()),
            c.max_inline_size.map(|v| v.ToDouble()),
            c.percent.map(f64::from),
            Some(c.percent_border_padding.ToDouble()),
            Some(c.is_constrained as u8 as f64),
            Some(c.is_collapsed as u8 as f64),
            Some(c.is_table_fixed as u8 as f64),
            Some(c.is_mergeable as u8 as f64),
        ]
    }
    #[test]
    fn table_column_and_cell_constraint_algorithms_match_cpp() {
        crate::test_thread::run(column_constraint_body);
    }
    fn column_constraint_body() {
        let _scope = LayoutHeapScope::new();
        let inputs =
            include_str!("../../../../artifacts/cpp-reference/table-column-constraints-input.tsv")
                .lines()
                .collect::<Vec<_>>();
        let results = include_str!(
            "../../../../artifacts/cpp-reference/table-column-constraints-results.tsv"
        )
        .lines()
        .collect::<Vec<_>>();
        assert_eq!(inputs.len(), 4416);
        assert_eq!(results.len(), inputs.len());
        for (index, (line, result)) in inputs.iter().zip(results).enumerate() {
            let v = line.split('\t').collect::<Vec<_>>();
            let actual = match v[0] {
                "column" => {
                    let mut builder = ComputedStyleBuilder::from_style(unsafe {
                        &*ComputedStyle::GetInitialStyleSingleton()
                    });
                    let vertical = v[7] == "1";
                    builder.SetWritingMode(if vertical {
                        WritingMode::kVerticalRl
                    } else {
                        WritingMode::kHorizontalTb
                    });
                    builder.SetVisibility(if v[6] == "1" {
                        EVisibility::kCollapse
                    } else {
                        EVisibility::kVisible
                    });
                    if vertical {
                        builder.SetHeight(&length(v[1]));
                        builder.SetMinHeight(&length(v[2]));
                        builder.SetMaxHeight(&length(v[3]));
                    } else {
                        builder.SetWidth(&length(v[1]));
                        builder.SetMinWidth(&length(v[2]));
                        builder.SetMaxWidth(&length(v[3]));
                    }
                    dump_column(&TableTypesCreateColumnFromTable(
                        unsafe { &*builder.TakeStyle() },
                        unit(v[4]),
                        v[5] == "1",
                    ))
                }
                "cell" => {
                    let mut c = CellInlineConstraint {
                        min_inline_size: unit(v[1]).unwrap(),
                        max_inline_size: unit(v[2]).unwrap(),
                        percent: percent(v[3]),
                        percent_border_padding: unit(v[4]).unwrap(),
                        is_constrained: v[5] == "1",
                    };
                    c.Encompass(&CellInlineConstraint {
                        min_inline_size: unit(v[6]).unwrap(),
                        max_inline_size: unit(v[7]).unwrap(),
                        percent: percent(v[8]),
                        percent_border_padding: unit(v[9]).unwrap(),
                        is_constrained: v[10] == "1",
                    });
                    vec![
                        Some(c.min_inline_size.ToDouble()),
                        Some(c.max_inline_size.ToDouble()),
                        c.percent.map(f64::from),
                        Some(c.percent_border_padding.ToDouble()),
                        Some(c.is_constrained as u8 as f64),
                    ]
                }
                "merge" => {
                    let mut c = Column::new(
                        unit(v[1]),
                        unit(v[2]),
                        percent(v[3]),
                        unit(v[4]).unwrap(),
                        v[5] == "1",
                        false,
                        v[6] == "1",
                        v[7] == "1",
                    );
                    c.Encompass(&Some(CellInlineConstraint {
                        min_inline_size: unit(v[8]).unwrap(),
                        max_inline_size: unit(v[9]).unwrap(),
                        percent: percent(v[10]),
                        percent_border_padding: unit(v[11]).unwrap(),
                        is_constrained: v[12] == "1",
                    }));
                    dump_column(&c)
                }
                _ => panic!("unknown source constraint case"),
            };
            let mut expected = result.split('\t');
            assert_eq!(expected.next().unwrap().parse::<usize>().unwrap(), index);
            let expected = expected
                .map(|v| {
                    if v == "none" {
                        None
                    } else {
                        Some(v.parse::<f64>().unwrap())
                    }
                })
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "source constraint case {index}: {line}");
        }
    }
}
