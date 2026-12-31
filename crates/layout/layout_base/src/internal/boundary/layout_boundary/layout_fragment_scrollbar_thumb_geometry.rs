//! Chromium ScrollbarTheme thumb geometry projection from retained Scrollbar
//! position/proportion state.

#![allow(non_snake_case)]

use super::*;
use crate::internal::scrollbar::Scrollbar;

// Source: core/scroll/scrollbar_theme.cc:195-217 and
//         cc/input/scroll_utils.cc:59-73.
#[inline(never)]
pub(super) fn SetScrollbarThumb(axis: &mut ScrollbarPaintAxis, scrollbar: &Scrollbar) {
    // Read the same native theme geometry as Scrollbar input. In particular,
    // ThumbPosition preserves ScrollbarTheme's saturated/truncated position.
    let geometry = scrollbar.ThemeGeometryAt(scrollbar.CurrentPos());
    axis.has_buttons = geometry.has_buttons;
    // The theme paints the thumb in ScrollbarTheme::ThumbRect (Fluent's
    // inset rect, scrollbar_theme_fluent.cc:62-90), and cc's
    // ScrollbarLayerDelegate::ThumbRect reads the same rect.
    let thumb = geometry.painted_thumb_rect;
    axis.thumb_offset = Offset {
        x: thumb.x() as f64,
        y: thumb.y() as f64,
    };
    axis.thumb_size = Size {
        width: thumb.width() as f64,
        height: thumb.height() as f64,
    };
    let offset = |rect: gfx::Rect| Offset {
        x: rect.x() as f64,
        y: rect.y() as f64,
    };
    let size = |rect: gfx::Rect| Size {
        width: rect.width() as f64,
        height: rect.height() as f64,
    };
    axis.theme_track_offset = offset(geometry.track_rect);
    axis.theme_track_size = size(geometry.track_rect);
    axis.back_button.offset = offset(geometry.back_button);
    axis.back_button.size = size(geometry.back_button);
    axis.forward_button.offset = offset(geometry.forward_button);
    axis.forward_button.size = size(geometry.forward_button);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;

    #[test]
    fn retained_scrollbar_state_drives_thumb_geometry() {
        let mut scrollbar = Scrollbar::new(
            null_mut(),
            crate::internal::scrollbar_orientation::ScrollbarOrientation::kHorizontalScrollbar,
            null_mut(),
            false,
            false,
            Default::default(),
            style_values::EScrollbarWidth::kAuto,
            10,
            25.0,
        );
        scrollbar.SetProportion(50, 100);
        scrollbar.SetFrameRect(&gfx::Rect::new(
            gfx::Point::new(0, 0),
            gfx::Size::new(100, 10),
        ));
        let mut axis = ScrollbarPaintAxis {
            horizontal: true,
            track_size: Size {
                width: 100.0,
                height: 10.0,
            },
            ..Default::default()
        };
        SetScrollbarThumb(&mut axis, &scrollbar);
        assert_eq!(axis.thumb_offset.x, 25.0);
        assert_eq!(axis.thumb_size.width, 50.0);

        assert!(scrollbar.Enabled());
        scrollbar.DisplayItemClient().ValidateForCommittedPaint();
        scrollbar.SetEnabled(false);
        assert!(!scrollbar.Enabled());
        assert_eq!(
            scrollbar.DisplayItemClient().GetPaintInvalidationReason(),
            foundation::PaintInvalidationReason::kScrollControl
        );

        // A disabled scrollbar has no painted thumb. Check the retained
        // position after re-enabling the theme geometry.
        SetScrollbarThumb(&mut axis, &scrollbar);
        assert_eq!(axis.thumb_size.width, 0.0);
        scrollbar.SetEnabled(true);
        scrollbar.OffsetDidChange(50.0);
        SetScrollbarThumb(&mut axis, &scrollbar);
        assert_eq!(axis.thumb_offset.x, 50.0);
    }
}
