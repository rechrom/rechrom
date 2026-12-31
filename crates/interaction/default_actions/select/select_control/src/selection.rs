// Copyright 2016 The Chromium Authors
// Use of this source code is governed by a BSD-style license in Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/forms/select_type.cc:2201-2253.
use crate::{control::PageSelectOperations, IListBoxSelectionOwner, SkipDirection};

// Both menu and list-box navigation use SelectType's live list indices.
pub(crate) fn NextValidOptionWithOperations(
    owner: &PageSelectOperations<'_, '_>,
    mut index: i32,
    direction: SkipDirection,
    mut skip: i32,
) -> Option<u64> {
    let mut last = None;
    index += direction as i32;
    while index >= 0 && index < owner.ListLen() as i32 {
        skip -= 1;
        if let Some(option) = owner.ListOption(index as usize) {
            if !owner.DisplayNone(&option)
                && !owner.Disabled(&option)
                && (owner.UsesMenuList() || owner.OptionHasLayout(&option))
            {
                last = Some(option);
                if skip <= 0 {
                    break;
                }
            }
        }
        index += direction as i32;
    }
    last
}
