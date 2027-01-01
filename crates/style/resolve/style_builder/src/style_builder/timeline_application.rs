// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Canonical ComputedStyle timeline definition lists, independent of animation data.
#![allow(non_snake_case)]
use super::*;
use foundation::AtomicString;
use layout_style::style::{
    computed_style_constants::TimelineAxis,
    style_timeline_scope::{StyleTimelineScope, StyleTimelineScopeType},
    timeline_inset::TimelineInset,
};

// ConvertViewTimelineName and ConvertTimelineScope deliberately convert
// unscoped AtomicString; ScopedCSSName belongs to timeline consumption.
fn Name(
    id: CSSPropertyID,
    v: &Value,
    none: bool,
) -> std::result::Result<AtomicString, LonghandApplicationError> {
    match v.Payload() {
        CSSValuePayload::kIdentifierClass(k) if none && k.0 == CSSValueID::kNone => {
            Ok(AtomicString::default())
        }
        CSSValuePayload::kCustomIdentClass(name) if name.property == CSSPropertyID::kInvalid => {
            Ok(name.name.clone())
        }
        _ => Err(LonghandApplicationError::InvalidValue(id)),
    }
}

fn Axis(
    id: CSSPropertyID,
    x: &Value,
) -> std::result::Result<TimelineAxis, LonghandApplicationError> {
    Ok(match Identifier(id, x).ok() {
        Some(CSSValueID::kBlock) => TimelineAxis::kBlock,
        Some(CSSValueID::kInline) => TimelineAxis::kInline,
        Some(CSSValueID::kX) => TimelineAxis::kX,
        Some(CSSValueID::kY) => TimelineAxis::kY,
        _ => return Err(LonghandApplicationError::InvalidValue(id)),
    })
}

// cpp: style_builder_converter.cc:3954-3963.
fn Inset(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    x: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<TimelineInset, LonghandApplicationError> {
    let CSSValuePayload::kValuePairClass(pair) = x.Payload() else {
        return Err(LonghandApplicationError::InvalidValue(id));
    };
    let side = |v: &Value| {
        if Identifier(id, v).ok() == Some(CSSValueID::kAuto) {
            Ok(Length::Auto().clone())
        } else {
            svg_application::ConvertLength(id, b, v, root, media)
        }
    };
    Ok(TimelineInset::new(
        &side(&pair.first)?,
        &side(&pair.second)?,
    ))
}

// cpp: css_to_style_map.cc:350-386, 796-799 and style_timeline.h:24-68.
// animation-timeline and timeline-trigger-source share the same conversion.
pub(super) fn MapAnimationTimeline(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    value: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<layout_style::style::css_timing_data::StyleTimeline, LonghandApplicationError> {
    use layout_style::style::{computed_style_constants::TimelineScroller, css_timing_data::StyleTimeline};
    use style_parser::css_value::ValueRef;
    let axis = |v: &Option<ValueRef>| {
        v.as_ref().map_or(Ok(TimelineAxis::kBlock), |v| Axis(id, v))
    };
    Ok(match value.Payload() {
        CSSValuePayload::kIdentifierClass(k) if matches!(k.0, CSSValueID::kNone | CSSValueID::kAuto) => {
            StyleTimeline::Keyword(k.0)
        }
        CSSValuePayload::kCustomIdentClass(name) if name.property == CSSPropertyID::kInvalid => {
            StyleTimeline::Name(name.name.clone())
        }
        CSSValuePayload::kScrollClass(scroll) => StyleTimeline::Scroll {
            axis: axis(&scroll.axis)?,
            scroller: match scroll.scroller.as_ref().map(|v| Identifier(id, v)).transpose()? {
                None | Some(CSSValueID::kNearest) => TimelineScroller::kNearest,
                Some(CSSValueID::kRoot) => TimelineScroller::kRoot,
                Some(CSSValueID::kSelf) => TimelineScroller::kSelf,
                _ => return Err(LonghandApplicationError::InvalidValue(id)),
            },
        },
        CSSValuePayload::kViewClass(view) => StyleTimeline::View {
            axis: axis(&view.axis)?,
            inset: match &view.inset {
                Some(inset) => Inset(id, b, inset, root, media)?,
                None => TimelineInset::default(),
            },
        },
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
) -> Result {
    use CSSPropertyID::*;
    let inherit = v.IsInheritedValue() || v.IsUnsetValue() && CSSProperty::Get(id).IsInherited();
    let initial = v.IsInitialValue()
        || v.IsUnsetValue() && !CSSProperty::Get(id).IsInherited()
        || inherit && parent.is_none();
    if inherit && parent.is_some() && v.IsInheritedValue() {
        b.SetHasExplicitInheritance();
        parent.unwrap().SetChildHasExplicitInheritance();
    }
    if initial {
        match id {
            kScrollTimelineName => {
                b.SetScrollTimelineName(&ComputedStyleInitialValues::InitialScrollTimelineName())
            }
            kScrollTimelineAxis => {
                b.SetScrollTimelineAxis(&ComputedStyleInitialValues::InitialScrollTimelineAxis())
            }
            kViewTimelineName => {
                b.SetViewTimelineName(&ComputedStyleInitialValues::InitialViewTimelineName())
            }
            kViewTimelineAxis => {
                b.SetViewTimelineAxis(&ComputedStyleInitialValues::InitialViewTimelineAxis())
            }
            kViewTimelineInset => {
                b.SetViewTimelineInset(&ComputedStyleInitialValues::InitialViewTimelineInset())
            }
            kTimelineScope => {
                b.SetTimelineScope(&ComputedStyleInitialValues::InitialTimelineScope())
            }
            _ => return Err(LonghandApplicationError::Unsupported(id)),
        }
        return Ok(());
    }
    if inherit {
        let p = parent.unwrap();
        match id {
            kScrollTimelineName => b.SetScrollTimelineName(p.ScrollTimelineName()),
            kScrollTimelineAxis => b.SetScrollTimelineAxis(p.ScrollTimelineAxis()),
            kViewTimelineName => b.SetViewTimelineName(p.ViewTimelineName()),
            kViewTimelineAxis => b.SetViewTimelineAxis(p.ViewTimelineAxis()),
            kViewTimelineInset => {
                if b.EffectiveZoom() != p.EffectiveZoom() {
                    return Err(LonghandApplicationError::Unsupported(id));
                }
                b.SetViewTimelineInset(p.ViewTimelineInset());
            }
            kTimelineScope => b.SetTimelineScope(p.TimelineScope()),
            _ => return Err(LonghandApplicationError::Unsupported(id)),
        }
        return Ok(());
    }
    if id == kTimelineScope {
        let scope = match Identifier(id, v).ok() {
            Some(CSSValueID::kNone) => {
                StyleTimelineScope::new(StyleTimelineScopeType::kNone, Vec::new())
            }
            // Converter supports this typed branch; production stable parser
            // rejects `all` because CSSTimelineScopeAll is experimental.
            Some(CSSValueID::kAll) => {
                StyleTimelineScope::new(StyleTimelineScopeType::kAll, Vec::new())
            }
            Some(_) => return Err(LonghandApplicationError::InvalidValue(id)),
            None => StyleTimelineScope::new(
                StyleTimelineScopeType::kNames,
                MapList(id, v, |x| Name(id, x, false))?,
            ),
        };
        b.SetTimelineScope(&scope);
        return Ok(());
    }
    match id {
        kScrollTimelineName | kViewTimelineName => {
            let names = MapList(id, v, |x| Name(id, x, true))?;
            if id == kScrollTimelineName {
                b.SetScrollTimelineName(&names);
            } else {
                b.SetViewTimelineName(&names);
            }
        }
        kScrollTimelineAxis | kViewTimelineAxis => {
            let axes = MapList(id, v, |x| Axis(id, x))?;
            if id == kScrollTimelineAxis {
                b.SetScrollTimelineAxis(&axes);
            } else {
                b.SetViewTimelineAxis(&axes);
            }
        }
        kViewTimelineInset => {
            let insets = MapList(id, v, |x| Inset(id, b, x, root, media))?;
            b.SetViewTimelineInset(&insets);
        }
        _ => return Err(LonghandApplicationError::Unsupported(id)),
    }
    Ok(())
}
