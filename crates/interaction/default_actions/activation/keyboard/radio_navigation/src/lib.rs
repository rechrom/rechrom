/*
 * Copyright (C) 2010 Google Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions are
 * met:
 *
 *     * Redistributions of source code must retain the above copyright
 * notice, this list of conditions and the following disclaimer.
 *     * Redistributions in binary form must reproduce the above
 * copyright notice, this list of conditions and the following disclaimer
 * in the documentation and/or other materials provided with the
 * distribution.
 *     * Neither the name of Google Inc. nor the names of its
 * contributors may be used to endorse or promote products derived from
 * this software without specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
 * "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
 * LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
 * A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
 * OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
 * SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
 * LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
 * DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
 * THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
/*
 * Copyright (C) 2005, 2011 Apple Inc. All rights reserved.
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
// Source: core/html/forms/radio_input_type.cc:47-53,104-173,321-338.
#![allow(non_snake_case)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioArrow {
    Up,
    Down,
    Left,
    Right,
}

// Kept: DOM traversal and focusability supplied by the current frame.
pub trait IRadioNavigationFrame {
    fn IsRightToLeft(&self) -> bool;
    fn UpdateStyleAndLayout(&self);
    fn NextRadioInGroup(&self, current: u64, forward: bool) -> Option<u64>;
    fn IsFocusable(&self, node: u64) -> bool;
}

pub struct RadioNavigationInput<'a> {
    pub node: u64,
    pub arrow: RadioArrow,
    pub frame: &'a dyn IRadioNavigationFrame,
}

// Kept: RadioInputType::FindNextFocusableRadioButtonInGroup and wrap policy.
pub trait IRadioNavigationEngine {
    fn Destination(&self, input: &RadioNavigationInput<'_>) -> Option<u64>;
}

pub struct RadioNavigationEngine;

impl IRadioNavigationEngine for RadioNavigationEngine {
    fn Destination(&self, input: &RadioNavigationInput<'_>) -> Option<u64> {
        let frame = input.frame;
        let forward = match input.arrow {
            RadioArrow::Down => true,
            RadioArrow::Up => false,
            RadioArrow::Left => frame.IsRightToLeft(),
            RadioArrow::Right => !frame.IsRightToLeft(),
        };
        frame.UpdateStyleAndLayout();
        let mut current = input.node;
        while let Some(next) = frame.NextRadioInGroup(current, forward) {
            if frame.IsFocusable(next) {
                return Some(next);
            }
            current = next;
        }
        // At the boundary, walk backwards from the original radio and
        // retain only the last focusable identity. Never wrap onto itself.
        let mut destination = None;
        current = input.node;
        while let Some(next) = frame.NextRadioInGroup(current, !forward) {
            if frame.IsFocusable(next) {
                destination = Some(next);
            }
            current = next;
        }
        destination
    }
}
