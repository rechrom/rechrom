//! Scroll-update consumption and overscroll routing values of
//! InputHandler::ScrollUpdate (cc/input/input_handler.cc:339-516); the
//! routing itself runs inline in input_handler.rs ScrollUpdate.

use crate::overscroll_behavior::OverscrollBehavior;
use compositor_tree::input_geometry::Vector2dF;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollConsumption {
    pub consumed_any_delta: bool,
    pub scrolled_content: bool,
    pub did_scroll: bool,
}

pub fn ClassifyScrollConsumption(
    residual_delta: Vector2dF,
    resolved_delta: Vector2dF,
    caused_scroll_x: bool,
    caused_scroll_y: bool,
    browser_controls_moved: bool,
    epsilon: f32,
) -> ScrollConsumption {
    let consumed_any_delta = (residual_delta.x() - resolved_delta.x()).abs() > epsilon
        || (residual_delta.y() - resolved_delta.y()).abs() > epsilon;
    let scrolled_content = caused_scroll_x || caused_scroll_y;
    ScrollConsumption {
        consumed_any_delta,
        scrolled_content,
        did_scroll: scrolled_content || browser_controls_moved,
    }
}

/// A latched touch can hit the edge midway through one update even if
/// the scroll chain consumes the entire gesture direction.
pub(crate) fn LocalOverscrollDelta(
    behavior: OverscrollBehavior,
    chain_remainder: Vector2dF,
    touch_excess: Option<Vector2dF>,
) -> Vector2dF {
    let mut delta = touch_excess.unwrap_or(chain_remainder);
    if !behavior.HasXLocalBorderEffects() {
        delta.set_x(0.);
    }
    if !behavior.HasYLocalBorderEffects() {
        delta.set_y(0.);
    }
    delta
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OverscrollRoutingResult {
    pub unused_scroll_delta: Vector2dF,
    pub accumulated_root_overscroll: Vector2dF,
    pub did_overscroll_root: bool,
    pub overscroll_behavior: OverscrollBehavior,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_touch_keeps_partial_impact_only_on_axes_with_border_effects() {
        use crate::overscroll_behavior::Type;
        let behavior = OverscrollBehavior::FromAxes(Type::kNone, Type::kContain);
        let consumed = Vector2dF::default();
        let excess = Vector2dF::new(8., -15.);
        assert_eq!(LocalOverscrollDelta(behavior, consumed, Some(excess)), Vector2dF::new(0., -15.));
        assert_eq!(LocalOverscrollDelta(behavior, consumed, None), consumed);
        assert_eq!(LocalOverscrollDelta(OverscrollBehavior::new(), consumed, Some(excess)), excess);
    }

    #[test]
    fn classifies_content_and_controls_independently() {
        let controls = ClassifyScrollConsumption(
            Vector2dF::new(2.0, 3.0),
            Vector2dF::new(2.0, 3.0),
            false,
            false,
            true,
            0.1,
        );
        assert!(!controls.consumed_any_delta);
        assert!(!controls.scrolled_content);
        assert!(controls.did_scroll);
    }
}
