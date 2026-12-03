/*
 * Copyright (C) 2006, 2008, 2010 Apple Inc. All rights reserved.
 * Copyright (C) 2010 Google Inc. All rights reserved.
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the copyright notice and this
 * disclaimer are retained. THIS SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/text_control_inner_elements.cc:224-252
// The search cancel button's default action over the live host input. The
// inner-editor and password-reveal elements are not connected yet.

use crate::default_actions_unit::default_event_handler::SearchCancelHost;
use crate::public::web::web_autofill_state::WebAutofillState;

pub struct SearchFieldCancelButtonElement;
impl SearchFieldCancelButtonElement {
    // Source: text_control_inner_elements.cc:231-247.
    pub(crate) fn HandleDefaultEventWithInput(
        input: &SearchCancelHost<'_, '_>,
        click: bool,
        button: Option<i16>,
    ) -> bool {
        if input.IsDisabledOrReadOnly() {
            return false;
        }
        if click && button == Some(0) {
            input.SetValueForUser(&[]);
            input.SetAutofillState(WebAutofillState::kNotFilled);
            input.OnSearch();
            return true;
        }
        false
    }
}
