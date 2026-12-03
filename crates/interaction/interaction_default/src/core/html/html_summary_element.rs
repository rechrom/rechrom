/*
 * Copyright (C) 2011 Nokia Corporation and/or its subsidiary(-ies)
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
// Source: third_party/blink/renderer/core/html/html_summary_element.cc:188-197
// The main summary's activation over the live DOM details owner; the details
// toggle task and name-group exclusivity are the default-action popup
// lifecycle's (default_actions_unit/popup_lifecycle.rs).

pub struct HTMLSummaryElement;
impl HTMLSummaryElement {
    // Source: html_summary_element.cc:188-197.
    pub fn HandleDOMActivate(
        is_main: bool,
        dom_activate: bool,
        target_is_clickable: impl FnOnce() -> bool,
        toggle_open: impl FnOnce(),
    ) -> bool {
        if is_main && dom_activate && !target_is_clickable() {
            toggle_open();
            return true;
        }
        false
    }
}
