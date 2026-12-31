/*
 * This file is part of the WebKit project.
 *
 * Copyright (C) 2009 Michelangelo De Simone <micdesim@gmail.com>
 * Copyright (C) 2010 Google Inc. All rights reserved.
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
// Source: email_input_type.h:42-97; email_input_type.cc:55-430.
// The live validation and value paths call these predicates over the
// element's value; the IDN conversion, localized type-mismatch text and the
// email-verification indicator are not connected yet.
use super::{
    base_text_input_type::ScriptRegexp, text_field_input_type::TextString,
    url_input_type::StripLeadingAndTrailingHtmlSpaces,
};
pub const kEmailPattern: &str = "[a-z0-9!#$%&'*+/=?^_`{|}~.-]+@[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)*";
pub struct EmailInputType;
impl EmailInputType {
    // Source: cc:80-83. StringView::Split preserves empty addresses.
    pub fn ParseMultipleValues(value: &[u16]) -> impl Iterator<Item = &[u16]> {
        value.split(|&ch| ch == b',' as u16)
    }
    pub fn IsValidEmailAddress(regexp: &dyn ScriptRegexp, address: &[u16]) -> bool {
        if address.is_empty() {
            return false;
        }
        let (offset, length) = regexp.Match(address, 0);
        offset == 0 && length == address.len()
    }
    // Source: cc:199-216. None is the source null String (valid), while
    // Some(empty) identifies an invalid empty item in a multiple-address list.
    pub fn FindInvalidAddressWithRegexp(
        regexp: &dyn ScriptRegexp,
        value: &[u16],
        multiple: bool,
    ) -> Option<TextString> {
        if value.is_empty() {
            return None;
        }
        if !multiple {
            return (!Self::IsValidEmailAddress(regexp, value)).then(|| value.to_vec());
        }
        for address in Self::ParseMultipleValues(value) {
            let address = StripLeadingAndTrailingHtmlSpaces(address);
            if !Self::IsValidEmailAddress(regexp, address) {
                return Some(address.to_vec());
            }
        }
        None
    }
    // Source: cc:287-297. No general TextField length clipping is introduced.
    pub fn SanitizeValueWithMultiple(proposed: &[u16], multiple: bool) -> TextString {
        let no_breaks: TextString = proposed
            .iter()
            .copied()
            .filter(|&ch| ch != 10 && ch != 13)
            .collect();
        if !multiple {
            return StripLeadingAndTrailingHtmlSpaces(&no_breaks).to_vec();
        }
        JoinAddresses(
            Self::ParseMultipleValues(&no_breaks)
                .map(|address| StripLeadingAndTrailingHtmlSpaces(address).to_vec()),
        )
    }
}
fn JoinAddresses(addresses: impl Iterator<Item = TextString>) -> TextString {
    let mut result = Vec::new();
    for (index, address) in addresses.enumerate() {
        if index != 0 {
            result.push(b',' as u16);
        }
        result.extend(address);
    }
    result
}
