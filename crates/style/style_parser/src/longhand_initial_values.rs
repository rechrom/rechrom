//! Specified values of longhands, before computed style resolution.
#![allow(non_snake_case)]
use crate::css_value::{CSSValuePayload, ValueRef};
use crate::css_values::Value;
use style_values::{CSSPropertyID as Id, CSSValueID};
use crate::css_primitive_value::UnitType;
use crate::css_values::{self as values, CSSValuePair};
use std::{cell::RefCell, collections::HashMap};
thread_local! {static INITIALS:RefCell<HashMap<Id,ValueRef>>=RefCell::new(HashMap::new());}
/// Longhand::InitialValue shared by shorthand parsing and serialization.
pub(super) fn InitialSpecified(id: Id) -> ValueRef {
    INITIALS.with(|cache| {
        cache
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| match id {
                // longhands_custom.cc:1461-1467,1485-1491,1511-1522,1535-1537,1561-1568.
                Id::kBorderImageSource => values::identifier(CSSValueID::kNone),
                Id::kBorderImageSlice => {
                    let value = values::numeric(100.0, UnitType::kPercentage);
                    let quad =
                        crate::css_border_image_slice_value::quad(std::array::from_fn(|_| {
                            value.clone()
                        }));
                    crate::css_border_image_slice_value::slice(quad, false)
                }
                Id::kBorderImageWidth | Id::kBorderImageOutset => {
                    let value = values::numeric(
                        if id == Id::kBorderImageWidth {
                            1.0
                        } else {
                            0.0
                        },
                        UnitType::kInteger,
                    );
                    crate::css_border_image_slice_value::quad(std::array::from_fn(|_| {
                        value.clone()
                    }))
                }
                Id::kBorderImageRepeat => {
                    let stretch = values::identifier(CSSValueID::kStretch);
                    Value::Shared(CSSValuePayload::kValuePairClass(CSSValuePair {
                        first: stretch.clone(),
                        second: stretch,
                        drop_identical: true,
                    }))
                }
                // longhands_custom.cc:4218-4220,4350-4352,4950-4952,5039-5041,5149-5151.
                Id::kFlexDirection | Id::kGridAutoFlow => values::identifier(CSSValueID::kRow),
                Id::kFlexWrap => values::identifier(CSSValueID::kNowrap),
                Id::kGridAutoColumns | Id::kGridAutoRows
                    if style_model::css_registry::CSS_REGISTRY.HasCanonical(Id::kGridAutoColumns) =>
                {
                    values::identifier(CSSValueID::kAuto)
                }
                Id::kGridTemplateAreas
                    if style_model::css_registry::CSS_REGISTRY.HasCanonical(Id::kGridTemplateAreas) =>
                {
                    values::identifier(CSSValueID::kNone)
                }
                _ => unreachable!(
                    "InitialValue call requires its owning longhand constructor: {id:?}"
                ),
            })
            .clone()
    })
}
