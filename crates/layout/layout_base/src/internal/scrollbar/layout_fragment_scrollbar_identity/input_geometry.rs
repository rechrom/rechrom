//! ScrollbarTheme geometry shared by input and paint. No Interaction dependency.
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! scrollbar_theme.cc:54-101,195-278; scrollbar_theme_aura.cc:158-190,467-482;
//! scrollbar_theme_mac.cc:346-357; custom_scrollbar_theme.cc:45-56,59-139.
use super::super::super::scrollbar_part::ScrollbarPart as P;
use super::*;
#[derive(Clone, Copy)]
pub struct NativeScrollbarGeometry {
    pub frame: gfx::Rect,
    pub track_rect: gfx::Rect,
    pub thumb_rect: gfx::Rect,
    pub track_position: i32,
    pub track_length: i32,
    pub thumb_position: i32,
    pub thumb_length: i32,
    pub has_buttons: bool,
    /// ScrollbarTheme::ThumbRect, the rect the theme paints the thumb in and
    /// cc's ScrollbarLayerDelegate::ThumbRect reads
    /// (scrollbar_layer_delegate.cc:89-93). ScrollbarThemeFluent narrows it
    /// to the thumb thickness and centers it across the track
    /// (scrollbar_theme_fluent.cc:62-90); hit testing keeps SplitTrack's
    /// full-thickness `thumb_rect` (scrollbar_theme.cc:69-96).
    pub painted_thumb_rect: gfx::Rect,
    before: gfx::Rect,
    after: gfx::Rect,
    /// ScrollbarTheme::BackButtonRect / ForwardButtonRect.
    pub back_button: gfx::Rect,
    pub forward_button: gfx::Rect,
}

/// ScrollbarThemeAura::Proportion (scrollbar_theme_aura.cc:59-62,448-454).
fn Proportion(width: style_values::EScrollbarWidth) -> f32 {
    match width {
        style_values::EScrollbarWidth::kNone => 0.0,
        style_values::EScrollbarWidth::kThin => 2.0 / 3.0,
        style_values::EScrollbarWidth::kAuto => 1.0,
    }
}
#[derive(Clone, Copy)]
pub struct NativeScrollbarScrollState {
    pub area_identity: usize,
    pub scroll_element_id: foundation::CompositorElementId,
    pub horizontal: bool,
    pub is_layout_view: bool,
    pub minimum_offset: gfx::Vector2dF,
    pub maximum_offset: gfx::Vector2dF,
    pub current_offset: gfx::Vector2dF,
}
impl Scrollbar {
    pub fn ThemeGeometryAt(&self, current: f32) -> NativeScrollbarGeometry {
        let frame = self.FrameRect();
        let horizontal = self.Orientation() == ScrollbarOrientation::kHorizontalScrollbar;
        let axis = |r: gfx::Rect| {
            if horizontal {
                (r.x(), r.width())
            } else {
                (r.y(), r.height())
            }
        };
        let (
            track,
            constrained,
            before,
            thumb,
            after,
            back_button,
            forward_button,
            has_buttons,
            painted_thumb,
        ) = if let Some(custom) = unsafe { self.custom.get().Get().as_ref() } {
                let track = custom.ThemeTrackRect();
                let constrained = custom.ConstrainTrackRect(&track);
                let (_, before, thumb, after) = custom.SplitTrack(
                    self.Enabled(),
                    self.VisibleSize(),
                    self.TotalSize(),
                    current,
                );
                let back = custom.ButtonRect(P::kBackButtonStartPart);
                let forward = custom.ButtonRect(P::kForwardButtonEndPart);
                let buttons = [
                    P::kBackButtonStartPart,
                    P::kForwardButtonStartPart,
                    P::kBackButtonEndPart,
                    P::kForwardButtonEndPart,
                ]
                .into_iter()
                .map(|p| axis(custom.ButtonRect(p)).1)
                .sum::<i32>();
                (
                    track,
                    constrained,
                    before,
                    thumb,
                    after,
                    back,
                    forward,
                    buttons <= axis(frame).1,
                    thumb,
                )
            } else {
                let (start, length) = axis(frame);
                let cross = if horizontal {
                    frame.height()
                } else {
                    frame.width()
                };
                let metrics = self.ThemeMetrics();
                let button = if !metrics.has_buttons {
                    0
                } else if metrics.uses_fluent_scrollbars {
                    // ScrollbarThemeFluent::ButtonSize
                    // (scrollbar_theme_fluent.cc:92-114): the desired length
                    // is scrollbar_button_length_ * Proportion * ScaleFromDIP;
                    // a frame too short for two buttons splits in half.
                    // Rechrom's scrollbar thickness (ScrollbarThemeThickness)
                    // carries no ScaleFromDIP factor, so neither does this.
                    let desired = (metrics.fluent_button_length as f32
                        * Proportion(self.CSSScrollbarWidth()))
                    .round() as i32;
                    if length < 2 * desired {
                        length / 2
                    } else {
                        desired
                    }
                } else {
                    // ScrollbarThemeAura::ButtonSize (scrollbar_theme_aura.cc:467-483).
                    cross.min(length / 2)
                };
                let back = if button == 0 {
                    gfx::Rect::default()
                } else if horizontal {
                    gfx::Rect::new(frame.origin(), gfx::Size::new(button, cross))
                } else {
                    gfx::Rect::new(frame.origin(), gfx::Size::new(cross, button))
                };
                let forward = if button == 0 {
                    gfx::Rect::default()
                } else if horizontal {
                    gfx::Rect::new(
                        gfx::Point::new(frame.right() - button, frame.y()),
                        back.size(),
                    )
                } else {
                    gfx::Rect::new(
                        gfx::Point::new(frame.x(), frame.bottom() - button),
                        back.size(),
                    )
                };
                let track = if length <= 2 * button {
                    gfx::Rect::default()
                } else if horizontal {
                    gfx::Rect::new(
                        gfx::Point::new(start + button, frame.y()),
                        gfx::Size::new(length - 2 * button, cross),
                    )
                } else {
                    gfx::Rect::new(
                        gfx::Point::new(frame.x(), start + button),
                        gfx::Size::new(cross, length - 2 * button),
                    )
                };
                let track_length = axis(track).1;
                let proportion = if self.TotalSize() > 0 {
                    self.VisibleSize() as f32 / self.TotalSize() as f32
                } else {
                    0.0
                };
                let thumb_length = if self.Enabled() {
                    ((proportion * track_length as f32).round() as i32)
                        .max(self.ThemeMetrics().minimum_thumb_length)
                        .min(track_length)
                } else {
                    0
                };
                let range = (self.TotalSize() - self.VisibleSize()) as f32;
                let thumb_position = if self.Enabled() && range != 0.0 {
                    let pos = current.max(0.0) * (track_length - thumb_length) as f32 / range;
                    if pos > 0.0 && pos < 1.0 {
                        1
                    } else {
                        pos as i32
                    }
                } else {
                    0
                };
                let (before, thumb, after) = if horizontal {
                    let thumb = gfx::Rect::new(
                        gfx::Point::new(track.x() + thumb_position, track.y()),
                        gfx::Size::new(thumb_length, frame.height()),
                    );
                    let before = gfx::Rect::new(
                        track.origin(),
                        gfx::Size::new(thumb_position + thumb_length / 2, track.height()),
                    );
                    let after = gfx::Rect::new(
                        gfx::Point::new(before.right(), track.y()),
                        gfx::Size::new(track.right() - before.right(), track.height()),
                    );
                    (before, thumb, after)
                } else {
                    let thumb = gfx::Rect::new(
                        gfx::Point::new(track.x(), track.y() + thumb_position),
                        gfx::Size::new(frame.width(), thumb_length),
                    );
                    let before = gfx::Rect::new(
                        track.origin(),
                        gfx::Size::new(track.width(), thumb_position + thumb_length / 2),
                    );
                    let after = gfx::Rect::new(
                        gfx::Point::new(track.x(), before.bottom()),
                        gfx::Size::new(track.width(), track.bottom() - before.bottom()),
                    );
                    (before, thumb, after)
                };
                // ScrollbarThemeFluent::ThumbRect (scrollbar_theme_fluent.cc:
                // 62-90): ScrollbarTheme::ThumbRect is empty without a thumb
                // (scrollbar_theme.cc:235-246); otherwise the thumb takes
                // ThumbThickness across the track (an even difference from
                // the track thickness, lines 143-155) and is centered,
                // Offset truncating the float offset to int.
                let painted_thumb = if thumb_length <= 0 {
                    gfx::Rect::default()
                } else if metrics.uses_fluent_scrollbars {
                    let width = self.CSSScrollbarWidth();
                    let raw_thickness = (metrics.fluent_thumb_thickness as f32
                        * Proportion(width))
                    .round() as i32;
                    let scrollbar_thickness =
                        layout_style_paint::scrollbar_metrics::ScrollbarThemeThickness(
                            metrics, width,
                        );
                    let thumb_thickness =
                        raw_thickness - ((scrollbar_thickness - raw_thickness) % 2);
                    let track_cross = if horizontal {
                        track.height()
                    } else {
                        track.width()
                    };
                    let offset_from_viewport = (track_cross - thumb_thickness) as f32 / 2.0;
                    let delta = (track_cross as f32 - thumb_thickness as f32 - offset_from_viewport)
                        as i32;
                    if horizontal {
                        gfx::Rect::new(
                            gfx::Point::new(thumb.x(), thumb.y() + delta),
                            gfx::Size::new(thumb.width(), thumb_thickness),
                        )
                    } else {
                        gfx::Rect::new(
                            gfx::Point::new(thumb.x() + delta, thumb.y()),
                            gfx::Size::new(thumb_thickness, thumb.height()),
                        )
                    }
                } else {
                    thumb
                };
                (
                    track,
                    track,
                    before,
                    thumb,
                    after,
                    back,
                    forward,
                    metrics.has_buttons,
                    painted_thumb,
                )
            };
        NativeScrollbarGeometry {
            frame,
            track_rect: track,
            thumb_rect: thumb,
            track_position: axis(constrained).0 - axis(frame).0,
            track_length: axis(constrained).1,
            thumb_position: axis(thumb).0 - axis(constrained).0,
            thumb_length: axis(thumb).1,
            has_buttons,
            painted_thumb_rect: painted_thumb,
            before,
            after,
            back_button,
            forward_button,
        }
    }
    /// Input is already in the containing frame, after the real FrameView /
    /// VisualViewport conversion. Source: paint_layer_scrollable_area.cc:388-398.
    pub fn ConvertContainingFramePointToScrollbar(&self, point: gfx::Point) -> gfx::Point {
        let Some(area) = (unsafe { self.scrollable_area.Get().as_ref() }) else {
            return point;
        };
        let box_ = unsafe { &*area.GetLayoutBox() };

        let local = box_.AbsoluteToLocalPointPhysical(
            &foundation::PhysicalOffset::new(
                foundation::LayoutUnit::from_signed(point.x()),
                foundation::LayoutUnit::from_signed(point.y()),
            ),
            Default::default(),
        );
        let offset = area.ScrollbarOffset(self);
        gfx::Point::new(
            local.left.Round() - offset.x(),
            local.top.Round() - offset.y(),
        )
    }
    pub fn InputScrollState(&self) -> Option<NativeScrollbarScrollState> {
        let area = unsafe { self.scrollable_area.Get().as_ref() }?;
        Some(NativeScrollbarScrollState {
            area_identity: area as *const _ as usize,
            scroll_element_id: area.GetScrollElementId(),
            horizontal: self.Orientation() == ScrollbarOrientation::kHorizontalScrollbar,
            is_layout_view: unsafe { &*area.GetLayoutBox() }.IsLayoutView(),
            minimum_offset: area.MinimumScrollOffset(),
            maximum_offset: area.MaximumScrollOffset(),
            current_offset: area.GetScrollOffset(),
        })
    }
    pub fn HitTestScrollbarPoint(&self, local: gfx::Point) -> P {
        if !self.ThemeMetrics().allows_hit_test || !self.Enabled() {
            return P::kNoPart;
        }
        let geometry = self.ThemeGeometryAt(self.CurrentPos());
        let point = gfx::Point::new(
            local.x() + geometry.frame.x(),
            local.y() + geometry.frame.y(),
        );
        if !geometry.frame.ContainsPoint(point) {
            return P::kNoPart;
        }
        if geometry.track_rect.ContainsPoint(point) {
            if geometry.thumb_rect.ContainsPoint(point) {
                return P::kThumbPart;
            }
            if geometry.before.ContainsPoint(point) {
                return P::kBackTrackPart;
            }
            if geometry.after.ContainsPoint(point) {
                return P::kForwardTrackPart;
            }
            return P::kTrackBGPart;
        }
        if geometry.back_button.ContainsPoint(point) {
            return P::kBackButtonStartPart;
        }
        if geometry.forward_button.ContainsPoint(point) {
            return P::kForwardButtonEndPart;
        }
        if let Some(custom) = unsafe { self.custom.get().Get().as_ref() } {
            if custom
                .ButtonRect(P::kBackButtonEndPart)
                .ContainsPoint(point)
            {
                return P::kBackButtonEndPart;
            }
            if custom
                .ButtonRect(P::kForwardButtonStartPart)
                .ContainsPoint(point)
            {
                return P::kForwardButtonStartPart;
            }
        }
        P::kScrollbarBGPart
    }
}
