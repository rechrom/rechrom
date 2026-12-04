//! Shared source fragment-export conversions and map vocabulary.
//!
//! These assembly-only helpers are consumed by fragment owner modules and
//! remain invisible to the standalone package API.

#![allow(non_snake_case)]

use super::*;

/// LayoutUnit::ToDouble (platform/geometry/layout_unit.h): the raw value
/// over kFixedPointDenominator. Converting the i32 raw value directly yields
/// the same exact f64 as the generic FixedPoint::ToDouble without its i128
/// widening (`__floattidf`), which ran for every rect a painter reads.
#[inline]
pub(super) fn Number(value: LayoutUnit) -> f64 {
    f64::from(value.RawValue()) / LayoutUnit::kFixedPointDenominator as f64
}

pub(super) fn InputId(object: *const LayoutObject) -> u64 {
    unsafe { object.as_ref() }
        .and_then(LayoutObject::DOMNodeHandle)
        .map_or(0, dom_node::Node::Id)
}

pub(super) fn PublicWritingMode(mode: StyleWritingMode) -> WritingMode {
    mode.into()
}

pub(super) type StyleSourceEntry = LayoutBoundaryStyleSourceEntry;
