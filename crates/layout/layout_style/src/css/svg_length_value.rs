// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! SVG animated length payloads share CSS numeric/math ownership. Parsing
//! remains in style_parser; native SVG resolves these values against live font
//! and layout data. Source: svg_length.h:68-95; svg_marker_element.cc:45-76.
use super::css_numeric_literal_value::CSSNumericLiteralValue;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct SVGMarkerLengthValues {
    pub width: Arc<CSSNumericLiteralValue>,
    pub height: Arc<CSSNumericLiteralValue>,
    pub ref_x: Arc<CSSNumericLiteralValue>,
    pub ref_y: Arc<CSSNumericLiteralValue>,
}

impl SVGMarkerLengthValues {
    #[allow(non_snake_case)]
    pub fn UsesUnit(&self, unit: super::css_primitive_value::UnitType) -> bool {
        [&self.width, &self.height, &self.ref_x, &self.ref_y]
            .into_iter()
            .any(|value| value.UsesUnit(unit))
    }
}

fn same(a: &Arc<CSSNumericLiteralValue>, b: &Arc<CSSNumericLiteralValue>) -> bool {
    Arc::ptr_eq(a, b) || **a == **b
}

impl PartialEq for SVGMarkerLengthValues {
    fn eq(&self, other: &Self) -> bool {
        same(&self.width, &other.width)
            && same(&self.height, &other.height)
            && same(&self.ref_x, &other.ref_x)
            && same(&self.ref_y, &other.ref_y)
    }
}

/// SVGFilterElement / SVGFilterPrimitiveStandardAttributes x, y, width and
/// height (svg_filter_element.cc:36-60,
/// svg_filter_primitive_standard_attributes.cc:41-65) after StyleCascade
/// token substitution. None is an unspecified attribute.
#[derive(Clone, Debug)]
pub struct SVGRegionLengthValues {
    pub x: Option<Arc<CSSNumericLiteralValue>>,
    pub y: Option<Arc<CSSNumericLiteralValue>>,
    pub width: Option<Arc<CSSNumericLiteralValue>>,
    pub height: Option<Arc<CSSNumericLiteralValue>>,
}

impl SVGRegionLengthValues {
    #[allow(non_snake_case)]
    pub fn UsesUnit(&self, unit: super::css_primitive_value::UnitType) -> bool {
        [&self.x, &self.y, &self.width, &self.height]
            .into_iter()
            .flatten()
            .any(|value| value.UsesUnit(unit))
    }
}

impl PartialEq for SVGRegionLengthValues {
    fn eq(&self, other: &Self) -> bool {
        let same_option = |a: &Option<Arc<CSSNumericLiteralValue>>,
                           b: &Option<Arc<CSSNumericLiteralValue>>| match (a, b) {
            (Some(a), Some(b)) => same(a, b),
            (None, None) => true,
            _ => false,
        };
        same_option(&self.x, &other.x)
            && same_option(&self.y, &other.y)
            && same_option(&self.width, &other.width)
            && same_option(&self.height, &other.height)
    }
}
