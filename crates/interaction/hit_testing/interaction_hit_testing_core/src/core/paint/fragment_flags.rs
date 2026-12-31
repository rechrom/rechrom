/*
 * Copyright (C) 2017 The Chromium Authors
 * Use of this source code is governed by a BSD-style license that can be
 * found in the Chromium LICENSE file.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/paint/box_fragment_painter.h:68-84,224-324,334-340
// Source: third_party/blink/renderer/core/paint/box_fragment_painter.cc:102-258,323-393,598-607,2220-3019
// Rust-only, call-scoped projections of source flags. An adapter reads these
// directly from the same resident fragment; no flag/geometry cache is kept.
#[derive(Clone, Copy, Default)]
pub struct FragmentFlags {
    pub can_traverse: bool,
    pub first_for_node: bool,
    pub can_paint_multiple_fragments: bool,
    pub hidden_for_paint: bool,
    pub atomic_inline: bool,
    pub self_painting_layer: bool,
    pub table_part: bool,
    pub table_row: bool,
    pub table_section: bool,
    pub svg_text: bool,
    pub opaque: bool,
    pub inline_box: bool,
    pub block_in_inline: bool,
    pub floating: bool,
    pub painted_atomically: bool,
    pub floating_descendants: bool,
    pub destroyed_or_moved: bool,
    pub clip_overflow: bool,
    pub scroll_container: bool,
    pub non_overlay_overscroll_container: bool,
    pub non_visible_overflow: bool,
    pub is_box: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Text,
    Line,
    Box,
}
#[derive(Clone, Copy)]
pub struct ItemFlags {
    pub kind: ItemKind,
    pub hidden_for_paint: bool,
    pub svg_text: bool,
    pub svg_bounding_box_transform: bool,
    pub svg_inline: bool,
    pub self_painting_layer: bool,
    pub floating: bool,
    pub inline_box: bool,
    pub block_in_inline: bool,
    pub ellipsis: bool,
    pub destroyed_or_moved: bool,
}
