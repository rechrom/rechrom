/*
 * Copyright (C) 2006, 2007, 2008, 2009, 2010, 2011, 2012 Apple Inc. All rights
 * reserved.
 *
 * Portions are Copyright (C) 1998 Netscape Communications Corporation.
 *
 * Other contributors:
 *   Robert O'Callahan <roc+@cs.cmu.edu>
 *   David Baron <dbaron@dbaron.org>
 *   Christian Biesinger <cbiesinger@web.de>
 *   Randall Jesup <rjesup@wgate.com>
 *   Roland Mainz <roland.mainz@informatik.med.uni-giessen.de>
 *   Josh Soref <timeless@mac.com>
 *   Boris Zbarsky <bzbarsky@mit.edu>
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Lesser General Public
 * License as published by the Free Software Foundation; either
 * version 2.1 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
 * Lesser General Public License for more details.
 *
 * You should have received a copy of the GNU Lesser General Public
 * License along with this library; if not, write to the Free Software
 * Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA 02110-1301, USA
 *
 * Alternatively, the contents of this file may be used under the terms
 * of either the Mozilla Public License Version 1.1, found at
 * http://www.mozilla.org/MPL/ (the "MPL") or the GNU General Public
 * License Version 2.0, found at http://www.fsf.org/copyleft/gpl.html
 * (the "GPL"), in which case the provisions of the MPL or the GPL are
 * applicable instead of those above. If you wish to allow use of your
 * version of this file only under the terms of one of those two
 * licenses (the MPL or the GPL) and not to allow others to use your
 * version of this file under the LGPL, indicate your decision by
 * deleting the provisions above and replace them with the notice and
 * other provisions required by the MPL or the GPL, as the case may be.
 * If you do not delete the provisions above, a recipient may use your
 * version of this file under any of the LGPL, the MPL or the GPL.
 */
// Copyright 2013 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15

// Source: third_party/blink/renderer/core/paint/paint_layer.h:77-91
// An integer mask preserves the source's bitwise combinations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct PaintLayerIteration(pub u32);

impl PaintLayerIteration {
    pub const kNegativeZOrderChildren: Self = Self(1);
    pub const kNormalFlowChildren: Self = Self(1 << 1);
    pub const kPositiveZOrderChildren: Self = Self(1 << 2);
    pub const kStackedChildren: Self = Self(1 | (1 << 2));
    pub const kNormalFlowAndPositiveZOrderChildren: Self = Self((1 << 1) | (1 << 2));
    pub const kAllChildren: Self = Self(1 | (1 << 1) | (1 << 2));
}

use crate::core::layout::hit_test_location::HitTestLocation;
use foundation::PhysicalRect;

// Source: paint_layer.cc:1304-1359,1383-1396,1426-1473,1578-1581,1890-1938
// Per-layer facts are read from its existing layout/style owner. This small
// value contains no tree, ComputedStyle, geometry cache, or engine reference.
#[derive(Clone, Copy)]
pub struct LayerLayoutFacts {
    pub layout_identity: usize,
    pub can_contain_fixed: bool,
    pub can_contain_absolute: bool,
    pub prepaint_clean: bool,
    pub layout_pending: bool,
    pub needs_layout: bool,
    pub child_layout_blocked: bool,
    pub fragment_less: bool,
    pub nonzero_effective_opacity: bool,
    pub stacking_context: bool,
    pub represented_by_transition_pseudo: bool,
    pub unbounded_descendant: bool,
    pub global_root_scroller: bool,
    pub svg_foreign_object: bool,
    pub has_clip_path: bool,
    pub has_border_shape: bool,
    pub clips_overflow_both_axes: bool,
    pub backface_hidden: bool,
    pub child_paint_blocked: bool,
    pub layout_inline: bool,
    pub can_traverse_fragments: bool,
    pub fragmented: bool,
    pub canvas: bool,
    pub canvas_layout_subtree: bool,
    pub view_transition_root: bool,
    pub has_view_transition_pseudo: bool,
}

#[derive(Clone, Copy)]
pub struct LayerFacts {
    pub root: bool,
    pub self_painting: bool,
    pub self_painting_descendant: bool,
    pub invisible_for_position_visibility: bool,
    pub ancestor_invisible_for_position_visibility: bool,
    pub preserves_3d: bool,
    pub has_3d_transform: bool,
    pub has_3d_descendant: bool,
    pub scrollable_area: bool,
    pub needs_reorder_overlay_controls: bool,
}

#[derive(Clone, Copy)]
pub struct LayerHitTestFeatures {
    pub unbounded_element: bool,
    pub border_radius_for_stacking_context: bool,
    pub container_transform_for_preserve_3d: bool,
    pub canvas_draw_element: bool,
}

// Source: paint_layer.cc:947-951,1005-1009
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OverflowClipBehavior {
    Respect,
    Ignore,
}

#[derive(Clone, Copy)]
pub struct LayerClipRect {
    pub rect: PhysicalRect,
    pub has_radius: bool,
    pub is_infinite: bool,
}
impl LayerClipRect {
    pub fn Intersects(&self, location: &HitTestLocation) -> bool {
        self.is_infinite || location.Intersects(&self.rect)
    }
}
