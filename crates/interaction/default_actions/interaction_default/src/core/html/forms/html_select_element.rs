/*
 * Copyright (C) 2010 Nokia Corporation and/or its subsidiary(-ies).
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 1999 Antti Koivisto (koivisto@kde.org)
 *           (C) 2001 Dirk Mueller (mueller@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2009, 2010, 2011 Apple Inc.
 * All rights reserved.
 *           (C) 2006 Alexey Proskuryakov (ap@nypop.com)
 * Copyright (C) 2010 Google Inc. All rights reserved.
 * Copyright (C) 2009 Torch Mobile Inc. All rights reserved.
 * (http://www.torchmobile.com/)
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB. If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/forms/html_select_element.h:493-504
// Source: core/html/forms/html_select_element.cc:778-821,1050-1187,1340-1348,1380-1416,1683-1689,1697-1737
// DOM owns the option collection and selectedness. This wrapper borrows those
// same owners and keeps no second option tree or selected-option cache.

pub struct HTMLSelectElement;
impl HTMLSelectElement {
    // Source: html_select_element.cc:1683-1689.
    pub fn ValueMissingWithState(
        required: bool,
        selected_index: Option<i32>,
        placeholder: bool,
    ) -> bool {
        required && selected_index.is_none_or(|index| index == 0 && placeholder)
    }
}

// Source: html_select_element.cc:1576-1580: FocusUnit code
// (interaction_focus core/html/forms/html_select_element.rs).
pub use interaction_focus::core::html::forms::html_select_element::NativeArrowKeyAxes;
