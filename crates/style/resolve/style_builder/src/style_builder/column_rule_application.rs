// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium column-rule converters into computed style GapDataList storage.
#![allow(non_snake_case)]
use super::*;
use layout_style::style::{
    gap_data::{GapData, GapValue, ValueRepeater},
    gap_data_list::GapDataList,
};
use style_values::EInsideLink;
// Blink css/resolver/style_builder_converter.cc:2585-2692. Only convert
// the pattern here. The number of slots for auto is known at paint time.
fn List<T: GapValue + 'static>(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    convert: impl Fn(&Value) -> std::result::Result<T, LonghandApplicationError>,
) -> std::result::Result<GapDataList<T>, LonghandApplicationError>
where
    T::VectorType: FromIterator<T>,
{
    let CSSValuePayload::kValueListClass(entries) = v.Payload() else {
        return Ok(GapDataList::from_value(&convert(v)?));
    };
    if entries.separator != crate::css_values::ListSeparator::Comma || entries.values.is_empty() {
        return Err(LonghandApplicationError::InvalidValue(id));
    }
    let mut result = GapDataList::with_capacity(entries.length() as u32);
    for entry in &entries.values {
        let data = if let CSSValuePayload::kRepeatClass(repeat) = entry.Payload() {
            let values = repeat
                .Values()
                .values
                .iter()
                .map(|value| convert(value))
                .collect::<std::result::Result<T::VectorType, _>>()?;
            let count = if repeat.IsAutoRepeatValue() {
                None
            } else {
                let (count, _) =
                    effects_application::Number(id, repeat.Repetitions(), b, root, media)?;
                Some((count as i32).max(1) as u32)
            };
            GapData::from_repeater(foundation::MakeGarbageCollected(ValueRepeater::new(
                values, count,
            )))
        } else {
            GapData::from_value(convert(entry)?)
        };
        result.AddGapData(&data);
    }
    Ok(result)
}

pub(super) fn Colors(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<GapDataList<StyleColor>, LonghandApplicationError> {
    // Lines 2631-2642. A single repeater still exposes a list of colors.
    if let CSSValuePayload::kValueListClass(list) = v.Payload() {
        let single = list.values.len() == 1 && !list.values[0].IsRepeatValue();
        if !single && b.InsideLink() != EInsideLink::kNotInsideLink {
            return Ok(GapDataList::DefaultGapColorDataList());
        }
    }
    List(id, b, v, root, media, |value| {
        color_ui_application::ConvertStyleColorValue(id, b, value)
    })
}

pub(super) fn Apply(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> Result {
    use CSSPropertyID::*;
    let inherit = v.IsInheritedValue() || v.IsUnsetValue() && CSSProperty::Get(id).IsInherited();
    let initial = v.IsInitialValue() || v.IsUnsetValue() && !inherit || inherit && parent.is_none();
    let inherited = parent.filter(|_| inherit && !initial);
    match id {
        kColumnRuleColor | kRowRuleColor => {
            let row = id == kRowRuleColor;
            let colors = if initial {
                GapDataList::DefaultGapColorDataList()
            } else if let Some(p) = inherited {
                if row {
                    p.RowRuleColor().clone()
                } else {
                    p.ColumnRuleColor().clone()
                }
            } else {
                Colors(id, b, v, root, media)?
            };
            if row {
                b.SetRowRuleColor(&colors);
            } else {
                b.SetColumnRuleColor(&colors);
            }
        }
        kColumnRuleStyle | kRowRuleStyle => {
            let row = id == kRowRuleStyle;
            let styles = if initial {
                GapDataList::DefaultGapStyleDataList()
            } else if let Some(p) = inherited {
                if row {
                    p.RowRuleStyle().clone()
                } else {
                    p.ColumnRuleStyle().clone()
                }
            } else {
                List(id, b, v, root, media, |value| {
                    ConvertBorderStyle(id, Identifier(id, value)?)
                })?
            };
            if row {
                b.SetRowRuleStyle(&styles);
            } else {
                b.SetColumnRuleStyle(&styles);
            }
        }
        kColumnRuleWidth | kRowRuleWidth => {
            let row = id == kRowRuleWidth;
            let widths = if initial {
                // custom longhands.cc:2732-2737, initial int is zoomed pixels.
                // RowRuleWidth custom:2767-2772 uses its computed style legacy value.
                let width = if row {
                    ComputedStyleInitialValues::InitialRowRuleWidth().GetLegacyValue()
                } else {
                    ComputedStyleInitialValues::InitialColumnRuleWidth().GetSingleValue()
                };
                GapDataList::from_value(&((width as f64 * b.EffectiveZoom() as f64) as i32))
            } else if let Some(p) = inherited {
                if p.EffectiveZoom() != b.EffectiveZoom() {
                    return Err(LonghandApplicationError::Unsupported(id));
                }
                if row {
                    p.RowRuleWidth().clone()
                } else {
                    p.ColumnRuleWidth().clone()
                }
            } else {
                List(id, b, v, root, media, |value| {
                    border_application::ConvertBorderWidthValue(id, b, value, root, media)
                        .map(|width| width.min(u16::MAX as i32))
                })?
            };
            if row {
                b.SetRowRuleWidth(&widths);
            } else {
                b.SetColumnRuleWidth(&widths);
            }
        }
        _ => return Err(LonghandApplicationError::Unsupported(id)),
    }
    if inherit && !initial {
        b.SetHasExplicitInheritance();
        parent.unwrap().SetChildHasExplicitInheritance();
    }
    Ok(())
}
