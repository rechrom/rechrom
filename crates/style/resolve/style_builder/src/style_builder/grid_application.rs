// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Canonical stable grid values; track construction is shared with the converter.
#![allow(non_snake_case)]
use style_parser::css_value::ValueRef;
use super::*;
use crate::css_values::ListSeparator;
use crate::resolver::position_repeat_application::ConvertLength;
use crate::resolver::style_builder_converter::{
    AppendIntegerGridRepeat, GridTrackListEntry, GridTrackSizeInput, StyleBuilderConverter,
};
use foundation::{MakeGarbageCollected, Member};
use layout_style::style::{
    computed_grid_template_areas::ComputedGridTemplateAreas,
    computed_grid_track_list::ComputedGridTrackList,
    computed_style_constants::GridAutoFlow,
    grid_track_list::{AutoRepeatType, GridAxisType, GridTrackList, GridTrackRepeatType},
    grid_track_size::GridTrackSize,
    ordered_named_grid_lines::NamedGridLine,
};

pub(super) fn IsGridProperty(id: CSSPropertyID) -> bool {
    matches!(
        id,
        CSSPropertyID::kGridTemplateAreas
            | CSSPropertyID::kGridTemplateRows
            | CSSPropertyID::kGridTemplateColumns
            | CSSPropertyID::kGridAutoRows
            | CSSPropertyID::kGridAutoColumns
            | CSSPropertyID::kGridAutoFlow
            | CSSPropertyID::kGridColumnStart
            | CSSPropertyID::kGridColumnEnd
            | CSSPropertyID::kGridRowStart
            | CSSPropertyID::kGridRowEnd
    )
}
// style_builder_converter.cc:1534-1597. Grid line counts use the shared
// integer CSSMath range and computed style kGridMaxTracks clamp.
fn Position(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<layout_style::style::grid_position::GridPosition, LonghandApplicationError>
{
    use layout_style::style::{grid_area::K_GRID_MAX_TRACKS, grid_position::GridPosition};
    let mut position = GridPosition::default();
    if let CSSValuePayload::kCustomIdentClass(name) = v.Payload() {
        position.SetNamedGridArea(&name.name);
        return Ok(position);
    }
    if matches!(v.Payload(), CSSValuePayload::kIdentifierClass(k) if k.0 == CSSValueID::kAuto) {
        return Ok(position);
    }
    let items = List(id, v)?;
    let span = matches!(items[0].Payload(), CSSValuePayload::kIdentifierClass(k) if k.0 == CSSValueID::kSpan);
    let mut index = usize::from(span);
    let mut count = 1;
    if let Some(v) = items.get(index) {
        if matches!(
            v.Payload(),
            CSSValuePayload::kNumericLiteralClass(_) | CSSValuePayload::kMathFunctionClass(_)
        ) {
            let number = typography_application::Scalar(id, b, v, root, media, false)?;
            let number = (number + 0.5).floor() as i32;
            count = if span {
                number.clamp(1, K_GRID_MAX_TRACKS)
            } else if number != 0 {
                number.clamp(-K_GRID_MAX_TRACKS, K_GRID_MAX_TRACKS)
            } else {
                1
            };
            index += 1;
        }
    }
    let mut name = foundation::AtomicString::default();
    if let Some(v) = items.get(index) {
        if let CSSValuePayload::kCustomIdentClass(ident) = v.Payload() {
            name = ident.name.clone();
            index += 1;
        }
    }
    if index != items.len() || index == usize::from(span) {
        return Err(LonghandApplicationError::InvalidValue(id));
    }
    if span {
        position.SetSpanPosition(count, &name);
    } else {
        position.SetExplicitPosition(count, &name);
    }
    Ok(position)
}
fn List(
    id: CSSPropertyID,
    v: &Value,
) -> std::result::Result<&[ValueRef], LonghandApplicationError> {
    match v.Payload() {
        CSSValuePayload::kValueListClass(list)
            if list.separator == ListSeparator::Space && !list.values.is_empty() =>
        {
            Ok(&list.values)
        }
        _ => Err(LonghandApplicationError::InvalidValue(id)),
    }
}
// cpp: style_builder_converter.cc:123-143 ConvertGridTrackBreadth.
fn Breadth(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<Length, LonghandApplicationError> {
    let breadth = match v.Payload() {
        CSSValuePayload::kIdentifierClass(k) => match k.0 {
            CSSValueID::kAuto => Length::Auto().clone(),
            CSSValueID::kMinContent => Length::MinContent().clone(),
            CSSValueID::kMaxContent => Length::MaxContent().clone(),
            _ => return Err(LonghandApplicationError::InvalidValue(id)),
        },
        CSSValuePayload::kNumericLiteralClass(n) if n.GetType() == UnitType::kFlex => {
            if n.DoubleValue() < 0.0 {
                return Err(LonghandApplicationError::InvalidValue(id));
            }
            Length::Flex(
                crate::css_value_clamping_utils::CSSValueClampingUtils::ClampLength(n.DoubleValue())
                    as f32,
            )
        }
        CSSValuePayload::kNumericLiteralClass(_) | CSSValuePayload::kMathFunctionClass(_) => {
            ConvertLength(id, v, b, root, media)?
        }
        _ => return Err(LonghandApplicationError::Unsupported(id)),
    };
    Ok(breadth)
}

// cpp: style_builder_converter.cc:1618-1635. Production typed values enter the
// same computed style constructor dispatch as the generic converter.
fn Track(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<GridTrackSize, LonghandApplicationError> {
    let input = if let CSSValuePayload::kFunctionClass(function) = v.Payload() {
        match (function.function_id, function.arguments.values.as_slice()) {
            (CSSValueID::kFitContent, [length]) => {
                GridTrackSizeInput::FitContent(Breadth(id, b, length, root, media)?)
            }
            (CSSValueID::kMinmax, [min, max]) => GridTrackSizeInput::MinMax(
                Breadth(id, b, min, root, media)?,
                Breadth(id, b, max, root, media)?,
            ),
            _ => return Err(LonghandApplicationError::Unsupported(id)),
        }
    } else {
        GridTrackSizeInput::Breadth(Breadth(id, b, v, root, media)?)
    };
    Ok(StyleBuilderConverter::ConvertGridTrackSizeFromBreadths(
        input,
    ))
}

// cpp: style_builder_converter.cc:1682-1833 ConvertGridTrackList, plain-track
// branch plus subgrid, bracketed line names and the shared integer-repeat
// converter. Auto-repeat retains its explicit unsupported collaborator.
fn TemplateTracks(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<ComputedGridTrackList, LonghandApplicationError> {
    let mut result =
        ComputedGridTrackList::new(&GridTrackList::default(), AutoRepeatType::kNoAutoRepeat);
    let mut line = 0u32;
    let values = List(id, v)?;
    let subgrid = matches!(
        values.first().map(|value| value.Payload()),
        Some(CSSValuePayload::kIdentifierClass(keyword)) if keyword.0 == CSSValueID::kSubgrid
    );
    let start = usize::from(subgrid);
    if subgrid {
        result.SetGridAxisType(GridAxisType::kSubgriddedAxis);
        result
            .GetMutableTrackList()
            .SetAxisType(GridAxisType::kSubgriddedAxis);
    }
    for value in &values[start..] {
        if let CSSValuePayload::kGridAutoRepeatClass(repeat) = value.Payload() {
            let (auto_type, repeat_type) = if repeat.kind == CSSValueID::kAutoFill {
                (AutoRepeatType::kAutoFill, GridTrackRepeatType::kAutoFill)
            } else if repeat.kind == CSSValueID::kAutoFit && !subgrid {
                (AutoRepeatType::kAutoFit, GridTrackRepeatType::kAutoFit)
            } else {
                return Err(LonghandApplicationError::InvalidValue(id));
            };
            let mut sizes = Vec::new();
            let mut auto_line = 0u32;
            for entry in &repeat.list.values {
                if let CSSValuePayload::kGridLineNamesClass(names) = entry.Payload() {
                    for name in &names.list.values {
                        let CSSValuePayload::kCustomIdentClass(name) = name.Payload() else {
                            return Err(LonghandApplicationError::InvalidValue(id));
                        };
                        let text = foundation::String::from_utf16(
                            name.name.utf16_units().unwrap_or_default(),
                        );
                        result
                            .GetMutableAutoRepeatNamedGridLines()
                            .entry(text)
                            .or_default()
                            .push(auto_line);
                        result
                            .GetMutableOrderedAutoRepeatNamedGridLines()
                            .entry(auto_line as usize)
                            .or_default()
                            .push(NamedGridLine::with_default_flags(&name.name));
                    }
                    if subgrid {
                        auto_line += 1;
                    }
                } else {
                    if subgrid {
                        return Err(LonghandApplicationError::InvalidValue(id));
                    }
                    sizes.push(Track(id, b, entry, root, media)?);
                    auto_line += 1;
                }
            }
            if auto_line == 0
                || !result
                    .GetMutableTrackList()
                    .AddRepeater(&sizes, repeat_type, 1, auto_line)
            {
                return Err(LonghandApplicationError::InvalidValue(id));
            }
            result.SetAutoRepeatType(auto_type);
            result.SetAutoRepeatInsertionPoint(line);
            line += 1;
            continue;
        }
        if let CSSValuePayload::kGridIntegerRepeatClass(repeat) = value.Payload() {
            let count =
                typography_application::Scalar(id, b, &repeat.repetitions, root, media, false)?;
            let repetitions = repeat.ClampRepetitions((count + 0.5).floor() as u32);
            let entries = repeat
                .list
                .values
                .iter()
                .map(|entry| {
                    if let CSSValuePayload::kGridLineNamesClass(names) = entry.Payload() {
                        let names = names
                            .list
                            .values
                            .iter()
                            .map(|name| match name.Payload() {
                                CSSValuePayload::kCustomIdentClass(name) => Ok(name.name.clone()),
                                _ => Err(LonghandApplicationError::InvalidValue(id)),
                            })
                            .collect::<std::result::Result<Vec<_>, _>>()?;
                        Ok(GridTrackListEntry::Names(names))
                    } else {
                        Track(id, b, entry, root, media).map(GridTrackListEntry::Track)
                    }
                })
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if !AppendIntegerGridRepeat(&mut result, &mut line, &entries, repetitions) {
                return Err(LonghandApplicationError::InvalidValue(id));
            }
            continue;
        }
        if let CSSValuePayload::kGridLineNamesClass(names) = value.Payload() {
            for name in &names.list.values {
                let CSSValuePayload::kCustomIdentClass(name) = name.Payload() else {
                    return Err(LonghandApplicationError::InvalidValue(id));
                };
                let text =
                    foundation::String::from_utf16(name.name.utf16_units().unwrap_or_default());
                result
                    .GetMutableNamedGridLines()
                    .entry(text)
                    .or_default()
                    .push(line);
                result
                    .GetMutableOrderedNamedGridLines()
                    .entry(line as usize)
                    .or_default()
                    .push(NamedGridLine::with_default_flags(&name.name));
            }
            if subgrid {
                line += 1;
                result
                    .GetMutableTrackList()
                    .IncrementNonAutoRepeatLineCount();
                result.GetMutableTrackList().AddRepeaterDefault(&vec![]);
            }
            continue;
        }
        if subgrid {
            return Err(LonghandApplicationError::InvalidValue(id));
        }
        let size = Track(id, b, value, root, media)?;
        result.GetMutableTrackList().AddRepeaterDefault(&vec![size]);
        line += 1;
    }
    Ok(result)
}
// cpp: style_builder_converter.cc:1490-1532. Typed first/second identifiers
// retain the canonical dense-only row spelling used by the source parser.
fn Flow(
    id: CSSPropertyID,
    v: &Value,
) -> std::result::Result<GridAutoFlow, LonghandApplicationError> {
    let items = List(id, v)?;
    if items.len() > 2 {
        return Err(LonghandApplicationError::InvalidValue(id));
    }
    let ident = |v: &Value| match v.Payload() {
        CSSValuePayload::kIdentifierClass(k) => Ok(k.0),
        _ => Err(LonghandApplicationError::InvalidValue(id)),
    };
    let first = ident(&items[0])?;
    let second = items.get(1).map(|v| ident(v)).transpose()?;
    Ok(match (first, second) {
        (CSSValueID::kRow, None) => GridAutoFlow::kAutoFlowRow,
        (CSSValueID::kColumn, None) => GridAutoFlow::kAutoFlowColumn,
        (CSSValueID::kRow, Some(CSSValueID::kDense)) | (CSSValueID::kDense, None) => {
            GridAutoFlow::kAutoFlowRowDense
        }
        (CSSValueID::kColumn, Some(CSSValueID::kDense)) => GridAutoFlow::kAutoFlowColumnDense,
        _ => return Err(LonghandApplicationError::InvalidValue(id)),
    })
}
pub(super) fn Apply(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    inherit: bool,
    initial: bool,
) -> Result {
    use CSSPropertyID::*;
    if initial {
        return ApplyInitial(id, b);
    }
    if inherit {
        let p = parent.unwrap();
        if v.IsInheritedValue() {
            b.SetHasExplicitInheritance();
            p.SetChildHasExplicitInheritance();
        }
        if matches!(
            id,
            kGridTemplateRows | kGridTemplateColumns | kGridAutoRows | kGridAutoColumns
        ) {
            if b.EffectiveZoom() != p.EffectiveZoom() {
                return Err(LonghandApplicationError::Unsupported(id));
            }
            match id {
                kGridTemplateRows => b.SetGridTemplateRows(p.SpecifiedGridTemplateRows()),
                kGridTemplateColumns => b.SetGridTemplateColumns(p.SpecifiedGridTemplateColumns()),
                kGridAutoRows => b.SetGridAutoRows(p.GridAutoRows()),
                kGridAutoColumns => b.SetGridAutoColumns(p.GridAutoColumns()),
                _ => unreachable!(),
            }
            return Ok(());
        }
        return ApplyInherit(id, b, p);
    }
    match id {
        // generated longhands.cc:8460-8466,8495-8501,8600-8606,8635-8641.
        kGridColumnStart | kGridColumnEnd | kGridRowStart | kGridRowEnd => {
            let position = Position(id, b, v, root, media)?;
            match id {
                kGridColumnStart => b.SetGridColumnStart(&position),
                kGridColumnEnd => b.SetGridColumnEnd(&position),
                kGridRowStart => b.SetGridRowStart(&position),
                kGridRowEnd => b.SetGridRowEnd(&position),
                _ => unreachable!(),
            }
            Ok(())
        }
        // cpp: style_builder_converter.cc:1602-1616; generated longhands.cc:8670.
        kGridTemplateAreas => {
            let areas = match v.Payload() {
                CSSValuePayload::kIdentifierClass(k) if k.0 == CSSValueID::kNone => {
                    Member::default()
                }
                CSSValuePayload::kGridTemplateAreasClass(areas) => {
                    Member::from_ptr(MakeGarbageCollected(ComputedGridTemplateAreas::new(
                        &areas.grid_area_map,
                        areas.row_count,
                        areas.column_count,
                    )))
                }
                _ => return Err(LonghandApplicationError::InvalidValue(id)),
            };
            b.SetGridTemplateAreasOwned(areas);
            Ok(())
        }
        kGridAutoFlow => {
            b.SetGridAutoFlow(Flow(id, v)?);
            Ok(())
        }
        kGridTemplateRows | kGridTemplateColumns => {
            let value = if matches!(v.Payload(),CSSValuePayload::kIdentifierClass(k) if k.0==CSSValueID::kNone)
            {
                Member::default()
            } else {
                Member::from_ptr(MakeGarbageCollected(TemplateTracks(id, b, v, root, media)?))
            };
            if id == kGridTemplateRows {
                b.SetGridTemplateRowsOwned(value);
            } else {
                b.SetGridTemplateColumnsOwned(value);
            }
            Ok(())
        }
        kGridAutoRows | kGridAutoColumns => {
            let sizes = if matches!(v.Payload(),CSSValuePayload::kIdentifierClass(k) if k.0==CSSValueID::kAuto)
            {
                vec![GridTrackSize::from_length(Length::Auto())]
            } else {
                List(id, v)?
                    .iter()
                    .map(|v| Track(id, b, v, root, media))
                    .collect::<std::result::Result<Vec<_>, _>>()?
            };
            let value = StyleBuilderConverter::ConvertGridTrackSizeListFromSizes(&sizes);
            if id == kGridAutoRows {
                b.SetGridAutoRowsOwned(value);
            } else {
                b.SetGridAutoColumnsOwned(value);
            }
            Ok(())
        }
        _ => Err(LonghandApplicationError::Unsupported(id)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{
        css_parser_mode::CSSParserMode,
        property_parser::{ParseDeclarationList, ParseProperty, PropertyParseErrorKind},
    };
    fn initial() -> &'static ComputedStyle {
        unsafe { &*ComputedStyle::GetInitialStyleSingleton() }
    }
    fn apply(b: &mut ComputedStyleBuilder, parent: Option<&ComputedStyle>, css: &str) {
        let parsed = ParseDeclarationList(
            &foundation::String::FromUtf8(css.as_bytes()),
            CSSParserMode::kHTMLStandardMode,
        );
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(!parsed.properties.is_empty());
        for p in parsed.properties {
            super::super::Apply(
                p.PropertyID(),
                b,
                parent,
                p.Value(),
                16.0,
                &MediaValuesCachedData::default(),
            )
            .unwrap();
        }
    }
    fn flow(b: &ComputedStyleBuilder) -> GridAutoFlow {
        unsafe { &*b.CloneStyle() }.GetGridAutoFlow()
    }
    fn rows(b: &ComputedStyleBuilder) -> &layout_style::style::grid_track_list::GridTrackList {
        unsafe { &*b.SpecifiedGridTemplateRows().Get() }.GetTrackList()
    }
    fn columns(b: &ComputedStyleBuilder) -> &layout_style::style::grid_track_list::GridTrackList {
        unsafe { &*b.SpecifiedGridTemplateColumns().Get() }.GetTrackList()
    }
    #[test]
    fn production_grid_areas_rectangles_computed_style_spans_and_implicit_lines() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut b = ComputedStyleBuilder::from_style(initial());
        apply(
            &mut b,
            None,
            r#"grid-template-areas:"head head head" "side main main" "side main main""#,
        );
        let areas = unsafe { &*b.GridTemplateAreas().Get() };
        assert_eq!((areas.row_count, areas.column_count), (3, 3));
        let main = &areas.named_areas[&foundation::String::from("main")];
        assert_eq!(
            (
                main.rows.StartLine(),
                main.rows.EndLine(),
                main.columns.StartLine(),
                main.columns.EndLine()
            ),
            (1, 3, 1, 3)
        );
        assert_eq!(
            areas.implicit_named_grid_row_lines[&foundation::String::from("side-start")],
            vec![1]
        );
        assert_eq!(
            areas.implicit_named_grid_row_lines[&foundation::String::from("side-end")],
            vec![3]
        );
        assert_eq!(
            areas.implicit_named_grid_column_lines[&foundation::String::from("main-start")],
            vec![1]
        );
        // Adjacent name/dots form distinct cells; repeated dots form one null cell.
        apply(&mut b, None, r#"grid-template-areas:"λ...123" "λ...123""#);
        let areas = unsafe { &*b.GridTemplateAreas().Get() };
        assert_eq!((areas.row_count, areas.column_count), (2, 3));
        assert_eq!(areas.named_areas.len(), 2);
        let parsed = ParseProperty(
            CSSPropertyID::kGridTemplateAreas,
            &foundation::String::FromUtf8(r#""λ...123" "λ...123""#.as_bytes()),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .unwrap();
        assert_eq!(parsed[0].Value().CssText().Utf8(), r#""λ . 123" "λ . 123""#);
        apply(&mut b, None, "grid-template-areas:none");
        assert!(b.GridTemplateAreas().Get().is_null());
    }
    #[test]
    fn production_grid_shorthands_build_tracks_and_reset_explicit_implicit_fields() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut b = ComputedStyleBuilder::from_style(initial());
        apply(&mut b, None, "grid-template:[line] 1fr / 1fr");
        let named = unsafe { &*b.SpecifiedGridTemplateRows().Get() };
        assert_eq!(
            named.GetNamedGridLines()[&foundation::String::from("line")],
            [0]
        );
        apply(&mut b, None, "grid-template:repeat(2,1fr) / 1fr");
        assert_eq!(rows(&b).RepeatCount(0, 0), 2);
        assert_eq!(columns(&b).TrackCountWithoutAutoRepeat(), 1);

        apply(
            &mut b,
            None,
            "grid-auto-flow:column dense;grid-auto-rows:17px;grid-auto-columns:2fr",
        );
        apply(
            &mut b,
            None,
            r#"grid-template:"a a" calc(10px + 10%) "b c" / 1fr 25%"#,
        );
        assert_eq!(flow(&b), GridAutoFlow::kAutoFlowColumnDense);
        assert_eq!(
            b.GridAutoRows()
                .RepeatTrackSize(0, 0)
                .MinTrackBreadth()
                .Pixels(),
            17.0
        );
        assert_eq!(rows(&b).TrackCountWithoutAutoRepeat(), 2);
        assert!(rows(&b)
            .RepeatTrackSize(0, 0)
            .MinTrackBreadth()
            .IsCalculated());
        assert!(rows(&b).RepeatTrackSize(1, 0).MinTrackBreadth().IsAuto());
        assert_eq!(
            columns(&b)
                .RepeatTrackSize(0, 0)
                .MaxTrackBreadth()
                .FlexValue(),
            1.0
        );
        assert_eq!(
            columns(&b)
                .RepeatTrackSize(1, 0)
                .MinTrackBreadth()
                .PercentValue(),
            25.0
        );
        apply(&mut b, None, "grid:20px 30px / 1fr 2fr");
        assert!(b.GridTemplateAreas().Get().is_null());
        assert_eq!(flow(&b), GridAutoFlow::kAutoFlowRow);
        assert!(b
            .GridAutoRows()
            .RepeatTrackSize(0, 0)
            .MinTrackBreadth()
            .IsAuto());
        assert!(b
            .GridAutoColumns()
            .RepeatTrackSize(0, 0)
            .MinTrackBreadth()
            .IsAuto());
        apply(&mut b, None, "grid:dense auto-flow 8px 12px / 1fr 40px");
        assert!(b.SpecifiedGridTemplateRows().Get().is_null());
        assert_eq!(columns(&b).TrackCountWithoutAutoRepeat(), 2);
        assert_eq!(flow(&b), GridAutoFlow::kAutoFlowRowDense);
        assert_eq!(b.GridAutoRows().RepeatSize(0), 2);
        assert_eq!(
            b.GridAutoRows()
                .RepeatTrackSize(0, 1)
                .MinTrackBreadth()
                .Pixels(),
            12.0
        );
        apply(&mut b, None, "grid:none / auto-flow dense 2fr");
        assert!(
            b.SpecifiedGridTemplateRows().Get().is_null()
                && b.SpecifiedGridTemplateColumns().Get().is_null()
        );
        assert_eq!(flow(&b), GridAutoFlow::kAutoFlowColumnDense);
        assert_eq!(
            b.GridAutoColumns()
                .RepeatTrackSize(0, 0)
                .MaxTrackBreadth()
                .FlexValue(),
            2.0
        );
        apply(&mut b, None, "grid:auto-flow / none");
        assert_eq!(flow(&b), GridAutoFlow::kAutoFlowRow);
        assert!(b
            .GridAutoRows()
            .RepeatTrackSize(0, 0)
            .MinTrackBreadth()
            .IsAuto());
        let expanded = ParseProperty(
            CSSPropertyID::kGrid,
            &foundation::String::from("none"),
            true,
            CSSParserMode::kHTMLStandardMode,
        )
        .unwrap();
        assert_eq!(expanded.len(), 6);
        assert!(expanded.iter().all(|p| p.IsImportant()));
        assert!(expanded
            .iter()
            .filter(|p| matches!(
                p.PropertyID(),
                CSSPropertyID::kGridAutoRows
                    | CSSPropertyID::kGridAutoColumns
                    | CSSPropertyID::kGridAutoFlow
            ))
            .all(|p| p.IsImplicit()));
    }
    #[test]
    fn production_grid_css_wide_uses_computed_style_inherit_and_initial_reset() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut p = ComputedStyleBuilder::from_style(initial());
        apply(
            &mut p,
            None,
            r#"grid:"a a" 30px / 1fr 2fr;grid-auto-flow:column dense;grid-auto-rows:4px;grid-auto-columns:5px"#,
        );
        let p = unsafe { &*p.TakeStyle() };
        let mut b = ComputedStyleBuilder::from_style(initial());
        apply(&mut b, Some(p), "grid:inherit");
        assert!(b.HasExplicitInheritance());
        assert_eq!(flow(&b), GridAutoFlow::kAutoFlowColumnDense);
        assert_eq!(b.GridTemplateAreas().Get(), p.GridTemplateAreas().Get());
        assert_eq!(
            b.SpecifiedGridTemplateColumns().Get(),
            p.SpecifiedGridTemplateColumns().Get()
        );
        assert_eq!(
            b.GridAutoRows()
                .RepeatTrackSize(0, 0)
                .MinTrackBreadth()
                .Pixels(),
            4.0
        );
        apply(&mut b, Some(p), "grid-template:unset");
        assert!(
            b.GridTemplateAreas().Get().is_null()
                && b.SpecifiedGridTemplateRows().Get().is_null()
                && b.SpecifiedGridTemplateColumns().Get().is_null()
        );
        assert_eq!(flow(&b), GridAutoFlow::kAutoFlowColumnDense);
        apply(&mut b, Some(p), "grid:initial");
        assert_eq!(flow(&b), GridAutoFlow::kAutoFlowRow);
        assert!(b
            .GridAutoRows()
            .RepeatTrackSize(0, 0)
            .MinTrackBreadth()
            .IsAuto());
        assert!(!p.GridTemplateAreas().Get().is_null());
        b.SetEffectiveZoom(2.0);
        let inherited = ParseProperty(
            CSSPropertyID::kGridTemplateRows,
            &foundation::String::from("inherit"),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .unwrap();
        assert_eq!(
            super::super::Apply(
                CSSPropertyID::kGridTemplateRows,
                &mut b,
                Some(p),
                inherited[0].Value(),
                16.0,
                &MediaValuesCachedData::default()
            ),
            Err(LonghandApplicationError::Unsupported(
                CSSPropertyID::kGridTemplateRows
            ))
        );
    }
    #[test]
    fn production_grid_invalid_area_and_shorthand_grammars_remain_rejected() {
        for (id, css, kind) in [
            (
                CSSPropertyID::kGridTemplateAreas,
                r#""""#,
                PropertyParseErrorKind::Invalid,
            ),
            (
                CSSPropertyID::kGridTemplateAreas,
                r#""a a" "a .""#,
                PropertyParseErrorKind::Invalid,
            ),
            (
                CSSPropertyID::kGridTemplateAreas,
                r#""a . a""#,
                PropertyParseErrorKind::Invalid,
            ),
            (
                CSSPropertyID::kGridTemplateAreas,
                r#""a" "." "a""#,
                PropertyParseErrorKind::Invalid,
            ),
            (
                CSSPropertyID::kGridTemplateAreas,
                r#""a b" "c""#,
                PropertyParseErrorKind::Invalid,
            ),
            (
                CSSPropertyID::kGridTemplateAreas,
                r#""a!""#,
                PropertyParseErrorKind::Invalid,
            ),
            (
                CSSPropertyID::kGridTemplate,
                "10px",
                PropertyParseErrorKind::Invalid,
            ),
            (
                CSSPropertyID::kGrid,
                "auto-flow dense / auto-flow",
                PropertyParseErrorKind::Invalid,
            ),
            (
                CSSPropertyID::kGridTemplate,
                r#""a" / repeat(2,1fr)"#,
                PropertyParseErrorKind::Invalid,
            ),
        ] {
            let error = ParseProperty(
                id,
                &foundation::String::from(css),
                false,
                CSSParserMode::kHTMLStandardMode,
            )
            .err()
            .unwrap_or_else(|| panic!("accepted {css}"));
            assert_eq!(error.kind, kind, "{css}");
        }
    }
}
