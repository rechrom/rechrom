/*
 * Copyright (C) 2008, 2011 Apple Inc. All Rights Reserved.
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions are met:
 * 1. Redistributions of source code must retain the above copyright notice,
 *    this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY EXPRESS OR IMPLIED
 * WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
 * IN NO EVENT SHALL APPLE INC. OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT,
 * INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
 * (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
 * LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND
 * ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
 * THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/scroll/scrollable_area.h:88-91,97-104
// Source: third_party/blink/renderer/core/scroll/scrollable_area.cc:1374-1402
// The resident ScrollableArea (PaintLayerScrollableArea, LocalFrameView's
// area) is owned by Layout; this module keeps the scroll values shared by the
// animators and the scrollbar gesture injection.
use interaction_input::ui::events::types::scroll_types::ScrollGranularity;

pub use crate::public::mojom::scroll::scroll_enums::{ScrollBehavior, ScrollType};

// Source: scrollable_area.h:88-91
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IncludeScrollbarsInRect {
    kExcludeScrollbars,
    kIncludeScrollbars,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollCompletionMode {
    kFinished,
    kZeroDelta,
    kInterruptedByScroll,
}

pub type ScrollCallback = Box<dyn FnOnce(ScrollCompletionMode)>;

// Source: scrollable_area.cc:1374-1402. The source area scales pixel gestures
// before the host injects them; Scrollbar owns its injected-sequence state.
pub(crate) fn InjectScrollbarGestureScroll(
    source: &dyn super::scrollbar::ScrollbarSource,
    kind: interaction_input::public::common::input::web_input_event::Type,
    delta: foundation::gfx::Vector2dF,
    granularity: ScrollGranularity,
) {
    use super::scrollbar::ScrollbarGesture;
    use foundation::gfx::Vector2dF;
    let scale = if matches!(
        granularity,
        ScrollGranularity::kScrollByPrecisePixel | ScrollGranularity::kScrollByPixel
    ) {
        source.InputEventsScaleFactor()
    } else {
        1.0
    };
    source.InjectScrollbarGesture(ScrollbarGesture {
        scroll_element_id: source.ScrollElementId(),
        delta: Vector2dF::new(delta.x() * scale, delta.y() * scale),
        granularity,
        gesture_type: kind,
    });
}
