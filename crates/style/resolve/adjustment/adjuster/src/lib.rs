/*
 * Copyright (C) 2013 Google, Inc.
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2003, 2004, 2005, 2006, 2007, 2008, 2009, 2010, 2011 Apple Inc.
 * All rights reserved.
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
// cpp: third_party/blink/renderer/core/css/resolver/style_adjuster.h
// cpp: third_party/blink/renderer/core/css/resolver/style_adjuster.cc
// Source commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// The selected adjustment service uses the shared branches below.
// StyleResolver retains the cache key and decides when each pass runs.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Style adjustment and its selectable control appearance service.
pub mod engine;
mod rules;
pub use appearance;
pub use engine::{
    IStyleAdjusterEngine, StyleAdjusterEngine, StyleAdjustmentContext, UncacheableStyleContext,
};
pub use rules::{
    AdjustEffectiveTouchAction, AdjustForForcedColorsMode, AdjustOverflow,
    AdjustStyleForHTMLElement, AdjustStyleForZIndex, ElementType, ElementTypeForCache,
};
