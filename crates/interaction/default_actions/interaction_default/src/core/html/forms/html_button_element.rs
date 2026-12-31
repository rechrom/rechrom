/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 1999 Antti Koivisto (koivisto@kde.org)
 *           (C) 2001 Dirk Mueller (mueller@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2010 Apple Inc. All rights reserved.
 *           (C) 2006 Alexey Proskuryakov (ap@nypop.com)
 * Copyright (C) 2007 Samuel Weinig (sam@webkit.org)
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 *
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/html_button_element.h:47-60,67-75,89-108,121,127-128
// Source: third_party/blink/renderer/core/html/forms/html_button_element.cc:206-309,316-337

use crate::default_actions_unit::default_event_handler::button::ButtonFormDefaults;
pub use dom::DOMButtonType as Type;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonFormDefaultResult {
    Continue,
    Handled,
    Stop,
}

/// HTMLButtonElement's algorithms over the live DOM button (its type,
/// activation and form-data entry); the element state lives on the DOM owner.
pub struct HTMLButtonElement;
impl HTMLButtonElement {
    // Source: html_button_element.cc:219-260. Command execution and keyboard
    // handling remain subsequent source stages, never forced into form submit.
    pub(crate) fn HandleFormDOMActivateWithOperations(
        operations: &ButtonFormDefaults<'_, '_>,
    ) -> ButtonFormDefaultResult {
        if let Some(form) = operations
            .Form()
            .filter(|_| !operations.IsDisabledFormControl())
        {
            let kind = operations.ControlType();
            if kind == Type::kButton && operations.HasAmbiguousCommand() {
                return ButtonFormDefaultResult::Stop;
            }
            if kind == Type::kSubmit {
                operations.PrepareForSubmission(&form);
                return ButtonFormDefaultResult::Handled;
            }
            if kind == Type::kReset {
                operations.ResetForm(&form);
                return ButtonFormDefaultResult::Handled;
            }
        }
        ButtonFormDefaultResult::Continue
    }
}
