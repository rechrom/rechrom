// Copyright 2014 The Chromium Authors. BSD-style license.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// ui/events/gesture_detection/snap_scroll_controller.cc:14-114.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    None,
    Pending,
    Horizontal,
    Vertical,
}

#[derive(Default)]
pub(super) struct SnapScrollController {
    mode: Mode,
    accumulated: (f32, f32),
    channel_scale: f32,
}

impl SnapScrollController {
    // gesture_provider_config_helper.cc:102-106. Use screen DIPs. Neither
    // pinch zoom nor a toolbar resize should change the rail width.
    pub(super) fn SetDisplaySize(&mut self, width: i32, height: i32) {
        self.channel_scale = if width > 0 && height > 0 {
            ((width as f32).hypot(height as f32) / 480.).clamp(1., 3.)
        } else {
            1.
        };
    }

    pub(super) fn Begin(&mut self) {
        self.mode = Mode::Pending;
        self.accumulated = (0., 0.);
    }

    // The gesture provider already retains the initial contact. Use its
    // displacement before removing slop, including on sub-threshold moves.
    pub(super) fn SetSnapScrollMode(&mut self, dx: f32, dy: f32, slop: f32) {
        if self.mode != Mode::Pending || dx * dx + dy * dy <= slop * slop {
            return;
        }
        let (x, y) = (dx.abs(), dy.abs());
        let bound = 2. * slop;
        if y == 0. || (x / y > 1.25 && y < bound) {
            self.mode = Mode::Horizontal;
        } else if x == 0. || (y / x > 1.25 && x < bound) {
            self.mode = Mode::Vertical;
        } else if x > bound && y > bound {
            self.mode = Mode::None;
        }
    }

    pub(super) fn UpdateSnapScrollMode(&mut self, dx: f32, dy: f32, slop: f32) {
        let (along, across) = match self.mode {
            Mode::Horizontal => (dx, dy),
            Mode::Vertical => (dy, dx),
            _ => return,
        };
        let channel = slop * 1.5 * self.channel_scale.max(1.);
        self.accumulated.0 += along.abs();
        self.accumulated.1 += across.abs();
        if self.accumulated.1 > channel {
            self.mode = Mode::None;
        } else if self.accumulated.0 > channel {
            self.accumulated = (0., 0.);
        }
    }

    pub(super) fn Constrain(&self, x: f32, y: f32) -> (f32, f32) {
        match self.mode {
            Mode::Horizontal => (x, 0.),
            Mode::Vertical => (0., y),
            _ => (x, y),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // snap_scroll_controller_unittest.cc:24-140. At a screen diagonal of
    // 800 DIP the escape distance is 20 DIP for an 8 DIP slop.
    #[test]
    fn leave_rail_on_cumulative_cross_motion_and_reset_on_next_down() {
        let mut snap = SnapScrollController::default();
        snap.SetDisplaySize(640, 480);
        snap.Begin();
        snap.SetSnapScrollMode(1., 17., 8.);
        snap.UpdateSnapScrollMode(5., 21., 8.);
        snap.UpdateSnapScrollMode(19., 0., 8.);
        assert_eq!(snap.Constrain(19., 2.), (0., 2.));
        snap.UpdateSnapScrollMode(-2., 0., 8.);
        assert_eq!(snap.Constrain(-2., 3.), (-2., 3.));
        snap.Begin();
        snap.SetSnapScrollMode(30., 1., 8.);
        assert_eq!(snap.Constrain(-4., 1.), (-4., 0.));
        snap.Begin();
        snap.SetSnapScrollMode(25., 21., 8.);
        snap.SetSnapScrollMode(1., 45., 8.);
        assert_eq!(snap.Constrain(1., 45.), (1., 45.));
    }
}
