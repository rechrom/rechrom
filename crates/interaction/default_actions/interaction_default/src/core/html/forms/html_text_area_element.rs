/* Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
 * This library is free software under the GNU Library General Public License,
 * version 2 or (at your option) any later version; see Chromium COPYING.LIB.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/html_text_area_element.h:52-58,100-108,122-124,153,159-160
// Source: third_party/blink/renderer/core/html/forms/html_text_area_element.cc:94-102,182-189,363-415,488-548,752-807
// The textarea's value, dirty flag and inner editor live on the DOM
// control-state owner; these are the class's algorithms over that owner.

use super::{
    base_text_input_type::NeedsToCheckDirtyFlag,
    text_field_input_type::TextString,
};

pub struct HTMLTextAreaElement;
impl HTMLTextAreaElement {
    // Source: html_text_area_element.cc:752-807. The ListedElement caller
    // applies willValidate before checking this control's constraint values.
    pub fn TooLongWithState(
        value: &[u16],
        max: i32,
        check: NeedsToCheckDirtyFlag,
        user_edit: bool,
    ) -> bool {
        (check == NeedsToCheckDirtyFlag::kIgnoreDirtyFlag || user_edit)
            && max >= 0
            && ComputeLengthForAPIValue(value) > max as usize
    }
    pub fn TooShortWithState(
        value: &[u16],
        min: i32,
        check: NeedsToCheckDirtyFlag,
        user_edit: bool,
    ) -> bool {
        let len = ComputeLengthForAPIValue(value);
        (check == NeedsToCheckDirtyFlag::kIgnoreDirtyFlag || user_edit)
            && min > 0
            && len > 0
            && len < min as usize
    }
}

// Source: html_text_area_element.cc:893-896: FocusUnit code
// (interaction_focus core/html/forms/html_text_area_element.rs).
pub use interaction_focus::core::html::forms::html_text_area_element::NativeArrowKeyAxes;
// Source: html_text_area_element.cc:94-102.
pub fn ComputeLengthForAPIValue(text: &[u16]) -> usize {
    text.len() - text.windows(2).filter(|pair| pair == &&[13, 10]).count()
}
// Source: html_text_area_element.cc:529-548.
pub fn SanitizeUserInputValue(proposed: &[u16], max: usize) -> TextString {
    let mut submission_length = 0;
    let mut i = 0;
    while i < proposed.len() {
        if proposed[i] == 13 && i + 1 < proposed.len() && proposed[i + 1] == 10 {
            i += 1;
            continue;
        }
        submission_length += 1;
        if submission_length == max {
            i += 1;
            break;
        }
        if submission_length > max {
            break;
        }
        i += 1;
    }
    if i > 0 && (0xd800..=0xdbff).contains(&proposed[i - 1]) {
        i -= 1;
    }
    proposed[..i].to_vec()
}

/// html_text_area_element.cc:512-548. Reuses the retained control's exact
/// WTF-16/API-length filtering in the synchronous paste default handler.
pub fn FilterBeforeTextInserted(
    text: &mut TextString,
    current: &[u16],
    max: i32,
    focused: bool,
    selected_text: Option<&[u16]>,
) -> bool {
    if max < 0 {
        return false;
    }
    let current_length = ComputeLengthForAPIValue(current);
    if current_length + ComputeLengthForAPIValue(text) < max as usize {
        return false;
    }
    let selected = if focused {
        ComputeLengthForAPIValue(
            selected_text.expect("textarea insertion requires prepared selection"),
        )
    } else {
        0
    };
    debug_assert!(current_length >= selected);
    let appendable = (max as usize).saturating_sub(current_length - selected);
    *text = SanitizeUserInputValue(text, appendable);
    selected == current_length && selected != 0 && !text.is_empty()
}
