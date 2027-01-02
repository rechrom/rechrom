/*
 * Copyright (C) 2010 Andras Becsi <abecsi@inf.u-szeged.hu>, University of
 * Szeged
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
 */

// cpp: third_party/blink/renderer/core/css/hash_tools.h:39-43,46
// Value is complete. FindValue is implemented by the generated keyword module
// and re-exported here as the original header declaration. Property/FindProperty
// remain with the separate generated property-name lookup work.

#[repr(C)]
pub struct Value {
    pub name_offset: i32,
    pub id: i32,
}

pub use crate::css_value_keywords::FindValue;

/// Chromium's generated gperf holes need one bit each. The occupied slots
/// name consecutive words in hash order, including after registry filtering.
/// The prefix count for each 32-slot group gives the word index in one popcnt.
pub(crate) struct KeywordIndex<const GROUPS: usize> {
    occupied: [u32; GROUPS],
    first: [u16; GROUPS],
}

impl<const GROUPS: usize> KeywordIndex<GROUPS> {
    pub(crate) const fn new(slots: &[i16], words: usize) -> Self {
        let mut index = Self { occupied: [0; GROUPS], first: [0; GROUPS] };
        let mut key = 0;
        let mut count = 0;
        while key < slots.len() {
            if key % 32 == 0 {
                index.first[key / 32] = count as u16;
            }
            if slots[key] >= 0 {
                assert!(slots[key] as usize == count);
                index.occupied[key / 32] |= 1 << (key % 32);
                count += 1;
            }
            key += 1;
        }
        assert!(count == words);
        index
    }

    #[inline]
    pub(crate) fn Lookup(&self, key: usize) -> Option<usize> {
        let group = key / 32;
        let bit = 1u32 << (key % 32);
        let mask = *self.occupied.get(group)?;
        if mask & bit == 0 {
            return None;
        }
        let rank = (mask & (bit - 1)).count_ones() as usize;
        Some(self.first[group] as usize + rank)
    }
}
