/*
 * Copyright (C) 2003, 2006, 2007, 2008, 2009, 2010, 2011, 2012 Apple Inc.
 * All rights reserved.
 *
 * Portions are Copyright (C) 1998 Netscape Communications Corporation.
 *
 * Other contributors:
 *   Robert O'Callahan <roc+@cs.cmu.edu>
 *   David Baron <dbaron@dbaron.org>
 *   Christian Biesinger <cbiesinger@gmail.com>, <cbiesinger@web.de>
 *   Randall Jesup <rjesup@wgate.com>
 *   Roland Mainz <roland.mainz@informatik.med.uni-giessen.de>
 *   Josh Soref <timeless@mac.com>
 *   Boris Zbarsky <bzbarsky@mit.edu>
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Lesser General Public
 * License as published by the Free Software Foundation; either
 * version 2.1 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Lesser General Public License for more details.
 *
 * You should have received a copy of the GNU Lesser General Public
 * License along with this library; if not, write to the Free Software
 * Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA 02110-1301, USA
 *
 * Alternatively, the contents of this file may be used under the terms
 * of either the Mozilla Public License Version 1.1, found at
 * http://www.mozilla.org/MPL/ (the "MPL") or the GNU General Public
 * License Version 2.0, found at http://www.fsf.org/copyleft/gpl.html
 * (the "GPL"), in which case the provisions of the MPL or the GPL are
 * applicable instead of those above.  If you wish to allow use of your
 * version of this file only under the terms of one of those two
 * licenses (the MPL or the GPL) and not to allow others to use your
 * version of this file under the LGPL, indicate your decision by
 * deletingthe provisions above and replace them with the notice and
 * other provisions required by the MPL or the GPL, as the case may be.
 * If you do not delete the provisions above, a recipient may use your
 * version of this file under any of the LGPL, the MPL or the GPL.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/paint/paint_layer_scrollable_area.cc:3331-3379
// Only the scrollbar use-counter branch of DidScrollWithScrollbar lives here.
// The resident PaintLayerScrollableArea (scroll geometry, page scroll, resize)
// is owned by Layout (layout_fragment_paint_layer_scrollable_area).

pub use crate::public::mojom::scroll::scrollbar_mode::ScrollbarMode;

use crate::core::scroll::scrollbar::ScrollbarPart;
use interaction_input::public::common::input::web_input_event::Type;

/// PaintLayerScrollableArea::DidScrollWithScrollbar's thumb branch,
/// paint_layer_scrollable_area.cc:3352-3364. DOM retains UseCounter storage.
#[derive(Clone, Copy, Debug)]
pub enum ScrollbarThumbUse {
    VerticalMouse,
    VerticalTouch,
    HorizontalMouse,
    HorizontalTouch,
    ReversedButtonDirection,
    VerticalButton,
    HorizontalButton,
    VerticalTrack,
    HorizontalTrack,
}
// Source paint_layer_scrollable_area.cc:3331-3379. The reversed-button
// feature is counted before the ordinary orientation-specific button feature.
pub fn PressedPartUseFeatures(
    part: ScrollbarPart,
    horizontal: bool,
    event_type: Type,
) -> [Option<ScrollbarThumbUse>; 2] {
    use ScrollbarPart::*;
    let mut first = None;
    let main = match part {
        kBackButtonEndPart | kForwardButtonStartPart => {
            first = Some(ScrollbarThumbUse::ReversedButtonDirection);
            if horizontal {
                ScrollbarThumbUse::HorizontalButton
            } else {
                ScrollbarThumbUse::VerticalButton
            }
        }
        kBackButtonStartPart | kForwardButtonEndPart => {
            if horizontal {
                ScrollbarThumbUse::HorizontalButton
            } else {
                ScrollbarThumbUse::VerticalButton
            }
        }
        kThumbPart => ThumbUseFeature(horizontal, event_type),
        kBackTrackPart | kForwardTrackPart => {
            if horizontal {
                ScrollbarThumbUse::HorizontalTrack
            } else {
                ScrollbarThumbUse::VerticalTrack
            }
        }
        _ => return [None, None],
    };
    [first, Some(main)]
}
pub fn ThumbUseFeature(horizontal: bool, event_type: Type) -> ScrollbarThumbUse {
    use interaction_input::public::common::input::web_input_event::WebInputEvent;
    match (horizontal, WebInputEvent::IsMouseEventType(event_type)) {
        (false, true) => ScrollbarThumbUse::VerticalMouse,
        (false, false) => ScrollbarThumbUse::VerticalTouch,
        (true, true) => ScrollbarThumbUse::HorizontalMouse,
        (true, false) => ScrollbarThumbUse::HorizontalTouch,
    }
}
