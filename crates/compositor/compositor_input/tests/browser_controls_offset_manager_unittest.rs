// Copyright 2013 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

//! Port of a focused set of cc/input/browser_controls_offset_manager_unittest.cc
//! cases (Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). The Rust
//! manager takes its client per call instead of retaining it, so the mock
//! client owns the manager slot and lends both halves to each call.

#![allow(non_snake_case)]

// layout_style declares untranslated symbols that layout_base provides at
// link time (compositor_tree -> paint_artifact -> paint_input_types).

use layout_base as _;
use compositor_input::browser_controls::{
    BrowserControlsDiagnostic, BrowserControlsEnvironment, BrowserControlsFeature,
    BrowserControlsReadEnvironment,
};
use compositor_input::browser_controls_offset_manager::BrowserControlsOffsetManager;
use compositor_input::browser_controls_offset_manager_client::{
    BrowserControlsOffsetManagerClient, BrowserControlsOffsetManagerQueries,
};
use compositor_input::browser_controls_params::BrowserControlsParams;
use compositor_input::browser_controls_state::BrowserControlsState;
use compositor_tree::input_geometry::{PointF, Vector2dF};
use scroll_animation::{TimeDelta, TimeTicks};

// Source: cc/input/browser_controls_offset_manager_unittest.cc:31
const kDeviceFramesPerSecond: i64 = 60;

// EXPECT_FLOAT_EQ (4 ULPs); a small absolute/relative tolerance here.
#[track_caller]
fn ExpectFloatEq(expected: f32, actual: f32) {
    let tolerance = 1e-5_f32.max(expected.abs() * 1e-6);
    assert!(
        (expected - actual).abs() <= tolerance,
        "expected {expected}, actual {actual}"
    );
}

// Source: cc/input/browser_controls_offset_manager_unittest.cc:33-174
// The LayerTreeImpl / LayerImpl members of the C++ mock serve only its
// unused rootScrollLayer() accessor and are not reproduced.
struct MockBrowserControlsOffsetManagerClient {
    redraw_needed_: bool,
    update_draw_properties_needed_: bool,
    browser_controls_params_: BrowserControlsParams,
    bottom_controls_shown_ratio_: f32,
    top_controls_shown_ratio_: f32,
    browser_controls_show_threshold_: f32,
    browser_controls_hide_threshold_: f32,
    viewport_scroll_offset_: PointF,
    max_viewport_scroll_offset_y_: f32,
}

impl MockBrowserControlsOffsetManagerClient {
    fn new(
        top_controls_height: f32,
        browser_controls_show_threshold: f32,
        browser_controls_hide_threshold: f32,
    ) -> Self {
        Self {
            redraw_needed_: false,
            update_draw_properties_needed_: false,
            browser_controls_params_: BrowserControlsParams {
                top_controls_height,
                ..BrowserControlsParams::default()
            },
            bottom_controls_shown_ratio_: 1.0,
            top_controls_shown_ratio_: 1.0,
            browser_controls_show_threshold_: browser_controls_show_threshold,
            browser_controls_hide_threshold_: browser_controls_hide_threshold,
            viewport_scroll_offset_: PointF::default(),
            max_viewport_scroll_offset_y_: 10000.0,
        }
    }

    // Source: cc/input/browser_controls_offset_manager_unittest.cc:121-128
    fn manager(&mut self) -> Box<BrowserControlsOffsetManager> {
        let show = self.browser_controls_show_threshold_;
        let hide = self.browser_controls_hide_threshold_;
        BrowserControlsOffsetManager::Create(self, show, hide, false)
    }

    // Source: cc/input/browser_controls_offset_manager_unittest.cc:130-135
    fn SetBrowserControlsParams(
        &mut self,
        manager: &mut BrowserControlsOffsetManager,
        params: BrowserControlsParams,
    ) {
        self.browser_controls_params_ = params;
        manager.OnBrowserControlsParamsChanged(self, params.animate_browser_controls_height_changes);
    }

    // Source: cc/input/browser_controls_offset_manager_unittest.cc:96-109
    fn AssertAndClamp(ratio: f32) -> f32 {
        assert!(!ratio.is_nan());
        assert!(ratio != f32::INFINITY);
        assert!(ratio != f32::NEG_INFINITY);
        ratio.max(0.0)
    }
}

impl BrowserControlsReadEnvironment for MockBrowserControlsOffsetManagerClient {
    type BeginMainFrameReason = ();
    fn OtherBeginMainFrameReason(&self) -> () {}
    // cc::features defaults: snap animation, height-change cancellation and
    // smooth scroll are all disabled.
    fn FeatureEnabled(&self, _feature: BrowserControlsFeature) -> bool {
        false
    }
    fn MonotonicTimeNow(&self) -> TimeTicks {
        TimeTicks::default()
    }
}

impl BrowserControlsEnvironment for MockBrowserControlsOffsetManagerClient {
    fn EmitDiagnostic(&mut self, _event: BrowserControlsDiagnostic) {}
}

impl BrowserControlsOffsetManagerQueries for MockBrowserControlsOffsetManagerClient {
    fn TopControlsHeight(&self) -> f32 {
        self.browser_controls_params_.top_controls_height
    }
    fn TopControlsMinHeight(&self) -> f32 {
        self.browser_controls_params_.top_controls_min_height
    }
    fn BottomControlsHeight(&self) -> f32 {
        self.browser_controls_params_.bottom_controls_height
    }
    fn BottomControlsMinHeight(&self) -> f32 {
        self.browser_controls_params_.bottom_controls_min_height
    }
    fn CurrentTopControlsShownRatio(&self) -> f32 {
        self.top_controls_shown_ratio_
    }
    fn CurrentBottomControlsShownRatio(&self) -> f32 {
        self.bottom_controls_shown_ratio_
    }
    fn ViewportScrollOffset(&self) -> PointF {
        self.viewport_scroll_offset_
    }
    fn MaxViewportScrollOffsetY(&self) -> f32 {
        self.max_viewport_scroll_offset_y_
    }
    fn OnlyExpandTopControlsAtPageTop(&self) -> bool {
        self.browser_controls_params_.only_expand_top_controls_at_page_top
    }
    fn HaveRootScrollNode(&self) -> bool {
        true
    }
    fn CurrentFrameInterval(&self) -> TimeDelta {
        TimeDelta::Seconds(1) / (kDeviceFramesPerSecond as i32)
    }
    fn DeviceScaleFactor(&self) -> f32 {
        1.0
    }
}

impl BrowserControlsOffsetManagerClient for MockBrowserControlsOffsetManagerClient {
    fn SetCurrentBrowserControlsShownRatio(
        &mut self,
        top_ratio: f32,
        bottom_ratio: f32,
        _manager: &mut BrowserControlsOffsetManager,
    ) {
        self.top_controls_shown_ratio_ = Self::AssertAndClamp(top_ratio);
        self.bottom_controls_shown_ratio_ = Self::AssertAndClamp(bottom_ratio);
    }
    fn DidChangeBrowserControlsPosition(&mut self, _manager: &mut BrowserControlsOffsetManager) {
        self.redraw_needed_ = true;
        self.update_draw_properties_needed_ = true;
    }
    fn SetNeedsCommit(&mut self, _reason: ()) {}
}

fn Params(
    top_controls_height: f32,
    top_controls_min_height: f32,
    bottom_controls_height: f32,
    bottom_controls_min_height: f32,
) -> BrowserControlsParams {
    BrowserControlsParams {
        top_controls_height,
        top_controls_min_height,
        bottom_controls_height,
        bottom_controls_min_height,
        ..BrowserControlsParams::default()
    }
}

fn Down(dy: f32) -> Vector2dF {
    Vector2dF::new(0.0, dy)
}

// Source: cc/input/browser_controls_offset_manager_unittest.cc:176-218
#[test]
fn EnsureScrollThresholdApplied() {
    let mut client = MockBrowserControlsOffsetManagerClient::new(100.0, 0.5, 0.5);
    let mut manager = client.manager();

    manager.ScrollBegin(&mut client);

    // Scroll down to hide the controls entirely.
    manager.ScrollBy(&mut client, &Down(30.0), false);
    ExpectFloatEq(-30.0, manager.ControlsTopOffset(&client));

    manager.ScrollBy(&mut client, &Down(30.0), false);
    ExpectFloatEq(-60.0, manager.ControlsTopOffset(&client));

    manager.ScrollBy(&mut client, &Down(100.0), false);
    ExpectFloatEq(-100.0, manager.ControlsTopOffset(&client));

    // Scroll back up a bit and ensure the controls don't move until we cross
    // the threshold.
    manager.ScrollBy(&mut client, &Down(-10.0), false);
    ExpectFloatEq(-100.0, manager.ControlsTopOffset(&client));

    manager.ScrollBy(&mut client, &Down(-50.0), false);
    ExpectFloatEq(-100.0, manager.ControlsTopOffset(&client));

    // After hitting the threshold, further scrolling up should result in the
    // top controls showing.
    manager.ScrollBy(&mut client, &Down(-10.0), false);
    ExpectFloatEq(-90.0, manager.ControlsTopOffset(&client));

    manager.ScrollBy(&mut client, &Down(-50.0), false);
    ExpectFloatEq(-40.0, manager.ControlsTopOffset(&client));

    // Reset the scroll threshold by going further up the page than the
    // initial threshold.
    manager.ScrollBy(&mut client, &Down(-100.0), false);
    ExpectFloatEq(0.0, manager.ControlsTopOffset(&client));

    // See that scrolling down the page now will result in the controls hiding.
    manager.ScrollBy(&mut client, &Down(20.0), false);
    ExpectFloatEq(-20.0, manager.ControlsTopOffset(&client));

    manager.ScrollEnd(&mut client, &Vector2dF::default());
}

// Source: cc/input/browser_controls_offset_manager_unittest.cc:220-267
#[test]
fn EnsureScrollThresholdAppliedWithMinHeight() {
    let mut client = MockBrowserControlsOffsetManagerClient::new(100.0, 0.5, 0.5);
    let mut manager = client.manager();

    // First, set the min-height.
    client.SetBrowserControlsParams(&mut manager, Params(100.0, 20.0, 0.0, 0.0));

    manager.ScrollBegin(&mut client);

    // Scroll down to hide the controls.
    manager.ScrollBy(&mut client, &Down(30.0), false);
    ExpectFloatEq(-30.0, manager.ControlsTopOffset(&client));

    manager.ScrollBy(&mut client, &Down(30.0), false);
    ExpectFloatEq(-60.0, manager.ControlsTopOffset(&client));

    // Controls should stop scrolling when we hit the min-height.
    manager.ScrollBy(&mut client, &Down(100.0), false);
    ExpectFloatEq(-80.0, manager.ControlsTopOffset(&client));

    // Scroll back up a bit and ensure the controls don't move until we cross
    // the threshold.
    manager.ScrollBy(&mut client, &Down(-20.0), false);
    ExpectFloatEq(-80.0, manager.ControlsTopOffset(&client));

    manager.ScrollBy(&mut client, &Down(-60.0), false);
    ExpectFloatEq(-80.0, manager.ControlsTopOffset(&client));

    // After hitting the threshold, further scrolling up should result in the
    // top controls starting to move.
    manager.ScrollBy(&mut client, &Down(-10.0), false);
    ExpectFloatEq(-70.0, manager.ControlsTopOffset(&client));

    manager.ScrollBy(&mut client, &Down(-50.0), false);
    ExpectFloatEq(-20.0, manager.ControlsTopOffset(&client));

    // Reset the scroll threshold by going further up the page than the
    // initial threshold.
    manager.ScrollBy(&mut client, &Down(-100.0), false);
    ExpectFloatEq(0.0, manager.ControlsTopOffset(&client));

    // See that scrolling down the page now will result in the controls hiding.
    manager.ScrollBy(&mut client, &Down(20.0), false);
    ExpectFloatEq(-20.0, manager.ControlsTopOffset(&client));

    manager.ScrollEnd(&mut client, &Vector2dF::default());
}

// Source: cc/input/browser_controls_offset_manager_unittest.cc:544-571
#[test]
fn PinchIgnoresScroll() {
    let mut client = MockBrowserControlsOffsetManagerClient::new(100.0, 0.5, 0.5);
    let mut manager = client.manager();

    // Hide the controls.
    manager.ScrollBegin(&mut client);
    ExpectFloatEq(0.0, manager.ControlsTopOffset(&client));

    manager.ScrollBy(&mut client, &Down(300.0), false);
    ExpectFloatEq(-100.0, manager.ControlsTopOffset(&client));

    manager.PinchBegin(&mut client);
    ExpectFloatEq(-100.0, manager.ControlsTopOffset(&client));

    // Scrolls are ignored during pinch.
    manager.ScrollBy(&mut client, &Down(-15.0), false);
    ExpectFloatEq(-100.0, manager.ControlsTopOffset(&client));
    manager.PinchEnd(&mut client);
    ExpectFloatEq(-100.0, manager.ControlsTopOffset(&client));

    // Scrolls should no long be ignored.
    manager.ScrollBy(&mut client, &Down(-15.0), false);
    ExpectFloatEq(-85.0, manager.ControlsTopOffset(&client));
    ExpectFloatEq(15.0, manager.ContentTopOffset(&client));
    manager.ScrollEnd(&mut client, &Vector2dF::default());

    assert!(manager.HasAnimation());
}

// Source: cc/input/browser_controls_offset_manager_unittest.cc:1103-1117
#[test]
fn ScrollByWithZeroHeightControlsIsNoop() {
    let mut client = MockBrowserControlsOffsetManagerClient::new(0.0, 0.5, 0.5);
    let mut manager = client.manager();
    manager.UpdateBrowserControlsState(
        &mut client,
        BrowserControlsState::kBoth,
        BrowserControlsState::kBoth,
        false,
        None,
    );

    manager.ScrollBegin(&mut client);
    let pending = manager.ScrollBy(&mut client, &Down(20.0), false);
    ExpectFloatEq(20.0, pending.y());
    ExpectFloatEq(0.0, manager.ControlsTopOffset(&client));
    ExpectFloatEq(0.0, manager.ContentTopOffset(&client));
    ExpectFloatEq(1.0, client.CurrentTopControlsShownRatio());
    manager.ScrollEnd(&mut client, &Vector2dF::default());
}

// Source: cc/input/browser_controls_offset_manager_unittest.cc:1119-1134
#[test]
fn ScrollThenRestoreBottomControls() {
    let mut client = MockBrowserControlsOffsetManagerClient::new(100.0, 0.5, 0.5);
    // As in Chromium, the first manager() call happens inside
    // SetBrowserControlsParams, after the new params are stored.
    let params = Params(0.0, 0.0, 100.0, 0.0);
    client.browser_controls_params_ = params;
    let mut manager = client.manager();
    manager.OnBrowserControlsParamsChanged(&mut client, params.animate_browser_controls_height_changes);
    manager.ScrollBegin(&mut client);
    manager.ScrollBy(&mut client, &Down(20.0), false);
    ExpectFloatEq(80.0, manager.ContentBottomOffset(&client));
    ExpectFloatEq(0.8, manager.BottomControlsShownRatio(&client));
    manager.ScrollEnd(&mut client, &Vector2dF::default());

    manager.ScrollBegin(&mut client);
    manager.ScrollBy(&mut client, &Down(-200.0), false);
    ExpectFloatEq(100.0, manager.ContentBottomOffset(&client));
    ExpectFloatEq(1.0, manager.BottomControlsShownRatio(&client));
    manager.ScrollEnd(&mut client, &Vector2dF::default());
}
