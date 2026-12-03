// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

//! Port of cc/trees/occlusion_unittest.cc (Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). cc::Occlusion lives in
//! compositor_tile with SimpleEnclosedRegion; the transform is the shared
//! gfx::Transform value.

#![allow(non_snake_case)]

// layout_style declares untranslated symbols that layout_base provides at
// link time (paint_artifact -> paint_input_types -> layout_style).

use layout_base as _;
use compositor_tile::occlusion::Occlusion;
use compositor_tile::simple_enclosed_region::SimpleEnclosedRegion;
use compositor_tree::geometry::{RRectF, Rect};
use compositor_values::transform::{RoundedRectTransformBackend, Transform as CcTransform};

// Occlusion never maps a rounded rect; the SkRRect capability is unused here.
struct NoRoundedRects;

impl RoundedRectTransformBackend for NoRoundedRects {
    fn TransformRoundedRect(_matrix: [f32; 9], _source: &RRectF, _output: &mut RRectF) -> bool {
        unreachable!("occlusion tests map no rounded rect")
    }
    fn IsRoundedRectValid(_value: &RRectF) -> bool {
        unreachable!("occlusion tests map no rounded rect")
    }
}

type Transform = CcTransform<NoRoundedRects>;

fn Region() -> SimpleEnclosedRegion {
    SimpleEnclosedRegion::default()
}
fn RegionWH(w: i32, h: i32) -> SimpleEnclosedRegion {
    SimpleEnclosedRegion::FromSize(w, h)
}
fn RegionXYWH(x: i32, y: i32, w: i32, h: i32) -> SimpleEnclosedRegion {
    SimpleEnclosedRegion::FromCoordinates(x, y, w, h)
}

fn Scaled(x: f32, y: f32) -> Transform {
    let mut transform = Transform::default();
    transform.transform_mut().Scale(x, y);
    transform
}

fn Translated(x: f32, y: f32) -> Transform {
    let mut transform = Transform::default();
    transform.transform_mut().Translate(x, y);
    transform
}

// Source: cc/trees/occlusion_unittest.cc:37-44 (EXPECT_OCCLUSION).
#[track_caller]
fn ExpectOcclusion(occlusion: &Occlusion<Transform>, rects: &[Rect; 4], expected: [bool; 4]) {
    for i in 0..rects.len() {
        assert_eq!(
            expected[i],
            occlusion.IsOccluded(rects[i]),
            "Test failed for index {i}."
        );
    }
}

fn QueryRects() -> [Rect; 4] {
    [
        Rect::new(0, 0, 10, 10),
        Rect::new(10, 0, 10, 10),
        Rect::new(0, 10, 10, 10),
        Rect::new(10, 10, 10, 10),
    ]
}

// Source: cc/trees/occlusion_unittest.cc:16-35
#[test]
fn HasOcclusion() {
    let mut empty = Occlusion::<Transform>::default();
    assert!(!empty.HasOcclusion());

    empty = Occlusion::new(&Transform::default(), Region(), Region());
    assert!(!empty.HasOcclusion());

    let outside_nonempty = Occlusion::new(&Transform::default(), RegionWH(10, 10), Region());
    assert!(outside_nonempty.HasOcclusion());

    let inside_nonempty = Occlusion::new(&Transform::default(), Region(), RegionWH(10, 10));
    assert!(inside_nonempty.HasOcclusion());

    let both_nonempty = Occlusion::new(&Transform::default(), RegionWH(10, 10), RegionWH(10, 10));
    assert!(both_nonempty.HasOcclusion());
}

// Source: cc/trees/occlusion_unittest.cc:46-72
#[test]
fn IsOccludedNoTransform() {
    let rects = QueryRects();
    let identity = Transform::default();

    let no_occlusion = Occlusion::<Transform>::default();
    ExpectOcclusion(&no_occlusion, &rects, [false, false, false, false]);

    let all_occluded_outside = Occlusion::new(&identity, RegionWH(20, 20), Region());
    ExpectOcclusion(&all_occluded_outside, &rects, [true, true, true, true]);

    let all_occluded_inside = Occlusion::new(&identity, Region(), RegionWH(20, 20));
    ExpectOcclusion(&all_occluded_inside, &rects, [true, true, true, true]);

    let all_occluded_mixed = Occlusion::new(&identity, RegionWH(10, 20), RegionXYWH(10, 0, 10, 20));
    ExpectOcclusion(&all_occluded_mixed, &rects, [true, true, true, true]);

    let some_occluded = Occlusion::new(&identity, RegionWH(10, 10), RegionXYWH(10, 10, 10, 10));
    ExpectOcclusion(&some_occluded, &rects, [true, false, false, true]);
}

// Source: cc/trees/occlusion_unittest.cc:74-116
#[test]
fn IsOccludedScaled() {
    let rects = QueryRects();
    let half_scale = Scaled(0.5, 0.5);
    let double_scale = Scaled(2.0, 2.0);

    let all_occluded_outside_half = Occlusion::new(&half_scale, RegionWH(10, 10), Region());
    let all_occluded_outside_double = Occlusion::new(&double_scale, RegionWH(40, 40), Region());
    ExpectOcclusion(&all_occluded_outside_half, &rects, [true, true, true, true]);
    ExpectOcclusion(&all_occluded_outside_double, &rects, [true, true, true, true]);

    let all_occluded_inside_half = Occlusion::new(&half_scale, Region(), RegionWH(10, 10));
    let all_occluded_inside_double = Occlusion::new(&double_scale, Region(), RegionWH(40, 40));
    ExpectOcclusion(&all_occluded_inside_half, &rects, [true, true, true, true]);
    ExpectOcclusion(&all_occluded_inside_double, &rects, [true, true, true, true]);

    let all_occluded_mixed_half =
        Occlusion::new(&half_scale, RegionWH(5, 10), RegionXYWH(5, 0, 5, 10));
    let all_occluded_mixed_double =
        Occlusion::new(&double_scale, RegionWH(20, 40), RegionXYWH(20, 0, 20, 40));
    ExpectOcclusion(&all_occluded_mixed_half, &rects, [true, true, true, true]);
    ExpectOcclusion(&all_occluded_mixed_double, &rects, [true, true, true, true]);

    let some_occluded_half = Occlusion::new(&half_scale, RegionWH(5, 5), RegionXYWH(5, 5, 5, 5));
    let some_occluded_double =
        Occlusion::new(&double_scale, RegionWH(20, 20), RegionXYWH(20, 20, 20, 20));
    ExpectOcclusion(&some_occluded_half, &rects, [true, false, false, true]);
    ExpectOcclusion(&some_occluded_double, &rects, [true, false, false, true]);
}

// Source: cc/trees/occlusion_unittest.cc:118-161
#[test]
fn IsOccludedTranslated() {
    let rects = QueryRects();
    let move_left = Translated(-100.0, 0.0);
    let move_down = Translated(0.0, 100.0);

    let all_occluded_outside_left =
        Occlusion::new(&move_left, RegionXYWH(-100, 0, 20, 20), Region());
    let all_occluded_outside_down =
        Occlusion::new(&move_down, RegionXYWH(0, 100, 20, 20), Region());
    ExpectOcclusion(&all_occluded_outside_left, &rects, [true, true, true, true]);
    ExpectOcclusion(&all_occluded_outside_down, &rects, [true, true, true, true]);

    let all_occluded_inside_left =
        Occlusion::new(&move_left, Region(), RegionXYWH(-100, 0, 20, 20));
    let all_occluded_inside_down =
        Occlusion::new(&move_down, Region(), RegionXYWH(0, 100, 20, 20));
    ExpectOcclusion(&all_occluded_inside_left, &rects, [true, true, true, true]);
    ExpectOcclusion(&all_occluded_inside_down, &rects, [true, true, true, true]);

    let all_occluded_mixed_left = Occlusion::new(
        &move_left,
        RegionXYWH(-100, 0, 10, 20),
        RegionXYWH(-90, 0, 10, 20),
    );
    let all_occluded_mixed_down = Occlusion::new(
        &move_down,
        RegionXYWH(0, 100, 10, 20),
        RegionXYWH(10, 100, 10, 20),
    );
    ExpectOcclusion(&all_occluded_mixed_left, &rects, [true, true, true, true]);
    ExpectOcclusion(&all_occluded_mixed_down, &rects, [true, true, true, true]);

    let some_occluded_left = Occlusion::new(
        &move_left,
        RegionXYWH(-100, 0, 10, 10),
        RegionXYWH(-90, 10, 10, 10),
    );
    let some_occluded_down = Occlusion::new(
        &move_down,
        RegionXYWH(0, 100, 10, 10),
        RegionXYWH(10, 110, 10, 10),
    );
    ExpectOcclusion(&some_occluded_left, &rects, [true, false, false, true]);
    ExpectOcclusion(&some_occluded_down, &rects, [true, false, false, true]);
}

// Source: cc/trees/occlusion_unittest.cc:163-202
#[test]
fn IsOccludedScaledAfterConstruction() {
    let rects = QueryRects();
    let half_transform = Scaled(0.5, 0.5);
    let double_transform = Scaled(2.0, 2.0);

    let mut all_occluded_outside = Occlusion::new(&Transform::default(), RegionWH(10, 10), Region());
    let all_occluded_outside_half =
        all_occluded_outside.GetOcclusionWithGivenDrawTransform(&half_transform);

    all_occluded_outside = Occlusion::new(&Transform::default(), RegionWH(40, 40), Region());
    let all_occluded_outside_double =
        all_occluded_outside.GetOcclusionWithGivenDrawTransform(&double_transform);

    ExpectOcclusion(&all_occluded_outside_half, &rects, [true, true, true, true]);
    ExpectOcclusion(&all_occluded_outside_double, &rects, [true, true, true, true]);

    let mut some_occluded =
        Occlusion::new(&Transform::default(), RegionWH(5, 5), RegionXYWH(5, 5, 5, 5));
    let some_occluded_half = some_occluded.GetOcclusionWithGivenDrawTransform(&half_transform);

    some_occluded =
        Occlusion::new(&Transform::default(), RegionWH(20, 20), RegionXYWH(20, 20, 20, 20));
    let some_occluded_double = some_occluded.GetOcclusionWithGivenDrawTransform(&double_transform);

    ExpectOcclusion(&some_occluded_half, &rects, [true, false, false, true]);
    ExpectOcclusion(&some_occluded_double, &rects, [true, false, false, true]);
}

// Source: cc/trees/occlusion_unittest.cc:204-215
#[test]
fn GetUnoccludedContentRectNoTransform() {
    let some_occluded =
        Occlusion::new(&Transform::default(), RegionWH(10, 10), RegionXYWH(10, 10, 10, 10));

    let full_query_result = some_occluded.GetUnoccludedContentRect(Rect::new(0, 0, 20, 20));
    assert_eq!(Rect::new(0, 0, 20, 20), full_query_result);

    let half_query_result = some_occluded.GetUnoccludedContentRect(Rect::new(10, 0, 10, 20));
    assert_eq!(Rect::new(10, 0, 10, 10), half_query_result);
}

// Source: cc/trees/occlusion_unittest.cc:217-241
#[test]
fn GetUnoccludedContentRectScaled() {
    let half_scale = Scaled(0.5, 0.5);
    let double_scale = Scaled(2.0, 2.0);

    let some_occluded_half = Occlusion::new(&half_scale, RegionWH(5, 5), RegionXYWH(5, 5, 5, 5));
    let some_occluded_double =
        Occlusion::new(&double_scale, RegionWH(20, 20), RegionXYWH(20, 20, 20, 20));
    let full_query_result_half = some_occluded_half.GetUnoccludedContentRect(Rect::new(0, 0, 20, 20));
    let full_query_result_double =
        some_occluded_double.GetUnoccludedContentRect(Rect::new(0, 0, 20, 20));
    assert_eq!(Rect::new(0, 0, 20, 20), full_query_result_half);
    assert_eq!(Rect::new(0, 0, 20, 20), full_query_result_double);

    let half_query_result_half =
        some_occluded_half.GetUnoccludedContentRect(Rect::new(10, 0, 10, 20));
    // As in Chromium, the "double" query also reads some_occluded_half.
    let half_query_result_double =
        some_occluded_half.GetUnoccludedContentRect(Rect::new(10, 0, 10, 20));
    assert_eq!(Rect::new(10, 0, 10, 10), half_query_result_half);
    assert_eq!(Rect::new(10, 0, 10, 10), half_query_result_double);
}

// Source: cc/trees/occlusion_unittest.cc:243-268
#[test]
fn GetUnoccludedContentRectTranslated() {
    let move_left = Translated(-100.0, 0.0);
    let move_down = Translated(0.0, 100.0);

    let some_occluded_left = Occlusion::new(
        &move_left,
        RegionXYWH(-100, 0, 10, 10),
        RegionXYWH(-90, 10, 10, 10),
    );
    let some_occluded_down = Occlusion::new(
        &move_down,
        RegionXYWH(0, 100, 0, 10),
        RegionXYWH(10, 110, 10, 10),
    );

    let full_query_result_left = some_occluded_left.GetUnoccludedContentRect(Rect::new(0, 0, 20, 20));
    let full_query_result_down = some_occluded_down.GetUnoccludedContentRect(Rect::new(0, 0, 20, 20));
    assert_eq!(Rect::new(0, 0, 20, 20), full_query_result_left);
    assert_eq!(Rect::new(0, 0, 20, 20), full_query_result_down);

    let half_query_result_left =
        some_occluded_left.GetUnoccludedContentRect(Rect::new(10, 0, 10, 20));
    let half_query_result_down =
        some_occluded_down.GetUnoccludedContentRect(Rect::new(10, 0, 10, 20));
    assert_eq!(Rect::new(10, 0, 10, 10), half_query_result_left);
    assert_eq!(Rect::new(10, 0, 10, 10), half_query_result_down);
}
