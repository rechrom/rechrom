// Copyright 2022 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/widget_event_handler.cc:166-177
// The widget ingress switch (widget_event_handler.cc:20-144,146-218) runs in
// the facade's native interaction transaction over the concrete frame
// (`interaction::native_interaction`); only the shared double-Alt-click
// predicate lives here.

use interaction_input::public::common::input::web_input_event::WebInputEvent;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;

// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: widget_event_handler.cc:166-177
pub fn IsDoubleAltClick(mouse_event: &WebMouseEvent) -> bool {
    let is_alt_pressed = mouse_event.GetModifiers() & WebInputEvent::kAltKey != 0;
    if !is_alt_pressed {
        return false;
    }
    mouse_event.click_count == 2
}
