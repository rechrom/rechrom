/*
 * (C) 1999-2003 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2008, 2012 Apple Inc. All rights reserved.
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
// cpp: third_party/blink/renderer/core/css/css_property_value_set.h:160-162,172-177,204-210,242-260,269-283,361-377,482-486
// cpp: third_party/blink/renderer/core/css/css_property_value_set.cc:137-148
// cpp: third_party/blink/renderer/core/css/css_property_value_set.h:112-118,122-222,227-236,241-285,296-313,316-339,341-459,462-539
// cpp: third_party/blink/renderer/core/css/css_property_value_set.cc:49-201,210-353,370-930,938-945
// CSSPropertyValueSetState retains the exact eight-byte packed base state.
// Property storage below is backed by real CSSPropertyValue/CSSValue payloads.

use crate::css_value::ValueRef;
use crate::at_rule_descriptors::{AtRuleDescriptorID, AtRuleDescriptorIDAsCSSPropertyID};
use crate::css_parser_mode::CSSParserMode;
use crate::css_property_names::CSSPropertyID;
use foundation::AtomicString;
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};

// cpp: css_property_value_set.h:283,482-486
// Direct dependencies: platform/wtf/hash_traits.h:203-223,241-243.
// Default HashTraits<unsigned> reserves 0 and unsigned(-1).
const HASH_EMPTY_VALUE: u32 = 0;
const HASH_DELETED_VALUE: u32 = u32::MAX;

// cpp: css_property_value_set.h:242,269-283
// Packed state shared by the mutable and immutable property stores.
#[repr(C)]
pub struct CSSPropertyValueSetState {
    bits_: AtomicU32,
    hash_: Cell<u32>,
}

#[allow(non_snake_case, non_upper_case_globals)]
impl CSSPropertyValueSetState {
    // cpp: css_property_value_set.h:242
    pub(crate) const kMaxArraySize: u32 = (1 << 24) - 1;

    // cpp: css_property_value_set.h:269-278
    const CSSParserModeShift: u32 = 24;
    const CSSParserModeMask: u32 = 0xF << Self::CSSParserModeShift;
    const IsMutableMask: u32 = 1 << 28;
    const ContainsCursorHandMask: u32 = 1 << 29;
    const MayHaveLogicalPropertiesMask: u32 = 1 << 30;
    const HasAllMask: u32 = 1 << 31;

    // cpp: css_property_value_set.h:244-248,283
    // Rust names distinguish the two protected constructor overloads.
    pub(crate) fn MutableBase(css_parser_mode: CSSParserMode) -> Self {
        Self {
            bits_: AtomicU32::new(Self::EncodeParserMode(css_parser_mode) | Self::IsMutableMask),
            hash_: Cell::new(HASH_EMPTY_VALUE),
        }
    }

    // cpp: css_property_value_set.h:250-260,283
    pub(crate) fn ImmutableBase(
        css_parser_mode: CSSParserMode,
        immutable_array_size: u32,
        contains_cursor_hand: bool,
    ) -> Self {
        let array_size = if immutable_array_size < Self::kMaxArraySize {
            immutable_array_size
        } else {
            Self::kMaxArraySize
        };
        Self {
            bits_: AtomicU32::new(
                array_size
                    | Self::EncodeParserMode(css_parser_mode)
                    | ((contains_cursor_hand as u32) * Self::ContainsCursorHandMask),
            ),
            hash_: Cell::new(HASH_EMPTY_VALUE),
        }
    }

    // The source's BitField::Value::encode also checks the field width.
    fn EncodeParserMode(css_parser_mode: CSSParserMode) -> u32 {
        debug_assert!((css_parser_mode as u32) < 16);
        (css_parser_mode as u32) << Self::CSSParserModeShift
    }

    // cpp: css_property_value_set.h:160-162
    pub fn CssParserMode(&self) -> CSSParserMode {
        // Safe conversion of the source static_cast; constructors are the only
        // producers of this field, and every defined enum value is represented.
        match (self.bits_.load(Ordering::Relaxed) & Self::CSSParserModeMask)
            >> Self::CSSParserModeShift
        {
            0 => CSSParserMode::kHTMLStandardMode,
            1 => CSSParserMode::kHTMLQuirksMode,
            2 => CSSParserMode::kSVGAttributeMode,
            3 => CSSParserMode::kCSSFontFaceRuleMode,
            4 => CSSParserMode::kCSSKeyframeRuleMode,
            5 => CSSParserMode::kCSSPropertyRuleMode,
            6 => CSSParserMode::kCSSFontPaletteValuesRuleMode,
            7 => CSSParserMode::kCSSPositionTryRuleMode,
            8 => CSSParserMode::kCSSFunctionDescriptorsMode,
            9 => CSSParserMode::kCSSCounterStyleRuleMode,
            10 => CSSParserMode::kUASheetMode,
            11 => CSSParserMode::kNumCSSParserModes,
            _ => unreachable!("parser mode was not produced by a constructor"),
        }
    }

    // cpp: css_property_value_set.h:172
    pub fn IsMutable(&self) -> bool {
        self.bits_.load(Ordering::Relaxed) & Self::IsMutableMask != 0
    }

    // cpp: css_property_value_set.h:173-175
    pub fn ContainsCursorHand(&self) -> bool {
        self.bits_.load(Ordering::Relaxed) & Self::ContainsCursorHandMask != 0
    }

    // cpp: css_property_value_set.h:177
    pub fn HasAllProperty(&self) -> bool {
        self.bits_.load(Ordering::Relaxed) & Self::HasAllMask != 0
    }

    // cpp: css_property_value_set.h:204-207
    pub fn GetExistingHash(&self) -> u32 {
        let hash = self.hash_.get();
        debug_assert_ne!(hash, HASH_EMPTY_VALUE);
        hash
    }

    // cpp: css_property_value_set.h:208-210
    pub fn ModifiedSinceHashing(&self) -> bool {
        self.hash_.get() == HASH_DELETED_VALUE
    }
}

// cpp: css_property_value_set.h:482-486
// Shared original cache invalidation algorithm.
#[allow(non_snake_case)]
pub(crate) fn InvalidateHashIfComputed(set: &mut CSSPropertyValueSetState) {
    if set.hash_.get() != HASH_EMPTY_VALUE {
        set.hash_.set(HASH_DELETED_VALUE);
    }
}

// cpp: css_property_value_set.h:361-377
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(i32)]
pub enum SetResult {
    kParseError = 0,
    kUnchanged = 1,
    kModifiedExisting = 2,
    kChangedPropertySet = 3,
}

// cpp: css_property_value_set.cc:137-139
// Rust names distinguish the three source overloads, with their actual types.
#[allow(non_snake_case)]
pub(crate) fn GetConvertedCSSPropertyID(property_id: CSSPropertyID) -> u16 {
    property_id as u16
}

// cpp: css_property_value_set.cc:141-143
#[allow(non_snake_case)]
pub(crate) fn GetConvertedCSSPropertyIDForCustomProperty(_: &AtomicString) -> u16 {
    CSSPropertyID::kVariable as u16
}

// cpp: css_property_value_set.cc:145-148
#[allow(non_snake_case)]
pub(crate) fn GetConvertedCSSPropertyIDForDescriptor(descriptor_id: AtRuleDescriptorID) -> u16 {
    AtRuleDescriptorIDAsCSSPropertyID(descriptor_id) as u16
}

const _: () = assert!(std::mem::size_of::<CSSPropertyValueSetState>() == 8);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immutable_set_header_is_charged_once_until_last_release() {
        let owner = memory_allocator::MemoryAllocator::new("ParsedRules");
        let set = ImmutableCSSPropertyValueSet::CreateIn(
            &[], CSSParserMode::kHTMLStandardMode, false, &owner,
        );
        let live = || owner.stats().unwrap().live_bytes;
        let bytes = live();
        assert!(bytes >= std::mem::size_of::<CSSPropertyValueSet>());
        let copy = set.ImmutableCopyIfNeeded();
        assert!(Rc::ptr_eq(&set, &copy));
        drop(set);
        assert_eq!(live(), bytes);
        let handle = CSSPropertyValueSetRuleHandle::FromImmutable(copy);
        let with_handle = live();
        assert!(with_handle > bytes);
        let shared = handle.ImmutableCopyIfNeeded();
        assert!(Rc::ptr_eq(&handle, &shared));
        let weak = Rc::downgrade(&shared);
        let mutable = handle.MutableCopy();
        let editable_bytes = live() - with_handle;
        assert!(editable_bytes > 0);
        drop((handle, shared));
        assert!(weak.upgrade().is_none());
        assert_eq!(live(), with_handle - bytes + editable_bytes);
        drop(weak);
        assert_eq!(live(), editable_bytes);

        let editable = CSSPropertyValueSetRuleHandle::FromMutable(mutable);
        let snapshot = editable.ImmutableCopyIfNeeded();
        drop(editable);
        assert!(!snapshot.IsMutable());
        assert_eq!(live(), with_handle);
        drop(snapshot);
        assert_eq!(live(), 0);
    }

    #[test]
    fn packed_fields_preserve_mode_and_bound_immutable_size() {
        let modes = [
            CSSParserMode::kHTMLStandardMode,
            CSSParserMode::kHTMLQuirksMode,
            CSSParserMode::kSVGAttributeMode,
            CSSParserMode::kCSSFontFaceRuleMode,
            CSSParserMode::kCSSKeyframeRuleMode,
            CSSParserMode::kCSSPropertyRuleMode,
            CSSParserMode::kCSSFontPaletteValuesRuleMode,
            CSSParserMode::kCSSPositionTryRuleMode,
            CSSParserMode::kCSSFunctionDescriptorsMode,
            CSSParserMode::kCSSCounterStyleRuleMode,
            CSSParserMode::kUASheetMode,
            CSSParserMode::kNumCSSParserModes,
        ];
        for mode in modes {
            let mutable = CSSPropertyValueSetState::MutableBase(mode);
            assert!(mutable.IsMutable());
            assert!(!mutable.ContainsCursorHand() && !mutable.HasAllProperty());
            assert_eq!(mutable.CssParserMode(), mode);
            for count in [
                0,
                1,
                CSSPropertyValueSetState::kMaxArraySize - 1,
                CSSPropertyValueSetState::kMaxArraySize,
                CSSPropertyValueSetState::kMaxArraySize + 1,
                u32::MAX,
            ] {
                let immutable = CSSPropertyValueSetState::ImmutableBase(mode, count, true);
                assert!(!immutable.IsMutable());
                assert!(immutable.ContainsCursorHand());
                assert!(!immutable.HasAllProperty());
                assert_eq!(immutable.CssParserMode(), mode);
                assert_eq!(
                    immutable.bits_.load(Ordering::Relaxed)
                        & CSSPropertyValueSetState::kMaxArraySize,
                    count.min(CSSPropertyValueSetState::kMaxArraySize)
                );
                assert_eq!(
                    immutable.bits_.load(Ordering::Relaxed)
                        & CSSPropertyValueSetState::MayHaveLogicalPropertiesMask,
                    0
                );
            }
        }
    }

    #[test]
    fn invalidation_distinguishes_unhashed_from_hashed_and_never_recovers() {
        let mut set = CSSPropertyValueSetState::MutableBase(CSSParserMode::kHTMLStandardMode);
        InvalidateHashIfComputed(&mut set);
        assert_eq!(set.hash_.get(), HASH_EMPTY_VALUE);
        assert!(!set.ModifiedSinceHashing());
        // Seed the private field to represent ComputeHash's result without
        // inventing a CSSValue implementation or exposing such a setter.
        set.hash_.set(3141592653);
        assert_eq!(set.GetExistingHash(), 3141592653);
        InvalidateHashIfComputed(&mut set);
        assert!(set.ModifiedSinceHashing());
        assert_eq!(set.GetExistingHash(), HASH_DELETED_VALUE);
        InvalidateHashIfComputed(&mut set);
        assert_eq!(set.GetExistingHash(), HASH_DELETED_VALUE);
        let fresh = CSSPropertyValueSetState::ImmutableBase(set.CssParserMode(), 0, false);
        assert!(!fresh.ModifiedSinceHashing());
        assert_eq!(fresh.hash_.get(), HASH_EMPTY_VALUE);
    }
}

use crate::css_property_name::CSSPropertyName;
use crate::css_property_value::CSSPropertyValue;
use crate::execution_context::ExecutionContext;
use crate::css_values::PropertySetCSSStyleDeclaration;
use crate::style_property_serializer::StylePropertySerializer;
use crate::css_value::CSSValue;
use crate::properties::css_property::CSSProperty;
use style_model::property_bitsets::kLogicalGroupProperties;
use foundation::{AddIntToHash, String};
use style_values::{CSSValueID};
use std::collections::HashSet;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

// cpp: css_property_value_set.cc:700-702 (AsText) reads StylePropertySerializer, the generated
// shorthand tables and CSSProperty directly; the CSSOM wrapper is
// PropertySetCSSStyleDeclaration (PropertySetCSSStyleDeclaration).
fn ShorthandForProperty(id: CSSPropertyID) -> Vec<CSSPropertyID> {
    style_model::property_metadata::ShorthandFor(id).to_vec()
}

// A template argument in the C++ overloads becomes an explicit typed key.
// Descriptors retain their source conversion and 'all' handling.
#[derive(Clone, Copy)]
pub enum PropertyKey<'a> {
    Property(CSSPropertyID),
    Custom(&'a AtomicString),
    Descriptor(AtRuleDescriptorID),
}
impl From<CSSPropertyID> for PropertyKey<'_> {
    fn from(id: CSSPropertyID) -> Self {
        Self::Property(id)
    }
}
impl<'a> From<&'a AtomicString> for PropertyKey<'a> {
    fn from(name: &'a AtomicString) -> Self {
        Self::Custom(name)
    }
}
impl From<AtRuleDescriptorID> for PropertyKey<'_> {
    fn from(id: AtRuleDescriptorID) -> Self {
        Self::Descriptor(id)
    }
}
impl PropertyKey<'_> {
    // cpp: css_property_value_set.cc:137-180
    fn Matches(self, p: &CSSPropertyValue) -> bool {
        match self {
            Self::Property(id) => p.PropertyID() as u16 == GetConvertedCSSPropertyID(id),
            Self::Custom(name) => {
                p.PropertyID() == CSSPropertyID::kVariable && p.CustomPropertyName() == name
            }
            Self::Descriptor(id) => {
                p.PropertyID() as u16 == GetConvertedCSSPropertyIDForDescriptor(id)
            }
        }
    }
    // cpp: css_property_value_set.cc:278-288. The custom-property overload
    // actually returns true even though the adjacent source comment says false.
    fn IsAffectedByAll(self) -> bool {
        match self {
            Self::Property(id) => crate::css_property_value::IsAffectedByAll(id),
            Self::Custom(_) => true,
            Self::Descriptor(_) => false,
        }
    }
}

pub type PropertySetRef = Rc<CSSPropertyValueSet, memory_allocator::MemoryAllocator>;

#[allow(non_snake_case)]
pub struct CSSPropertyValueSet {
    state: CSSPropertyValueSetState,
    properties: Vec<CSSPropertyValue, memory_allocator::MemoryAllocator>,
}
// Source derived classes own their storage; Rust separates mutable APIs from
// the base view, and Rc retains the original GC references without fake values.
pub struct MutableCSSPropertyValueSet {
    set: CSSPropertyValueSet,
    cssom_wrapper_: Option<std::rc::Weak<PropertySetCSSStyleDeclaration>>,
}
pub struct ImmutableCSSPropertyValueSet;
impl Deref for MutableCSSPropertyValueSet {
    type Target = CSSPropertyValueSet;
    fn deref(&self) -> &Self::Target {
        &self.set
    }
}
impl DerefMut for MutableCSSPropertyValueSet {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.set
    }
}

#[allow(non_snake_case)]
impl CSSPropertyValueSet {
    // cpp: css_property_value_set.h:497-539
    pub fn PropertyCount(&self) -> usize {
        self.properties.len()
    }
    pub fn IsEmpty(&self) -> bool {
        self.PropertyCount() == 0
    }
    pub fn PropertyAt(&self, index: usize) -> &CSSPropertyValue {
        &self.properties[index]
    }
    pub fn Properties(&self) -> &[CSSPropertyValue] {
        &self.properties
    }
    pub fn CssParserMode(&self) -> CSSParserMode {
        self.state.CssParserMode()
    }
    pub fn IsMutable(&self) -> bool {
        self.state.IsMutable()
    }
    pub fn ContainsCursorHand(&self) -> bool {
        self.state.ContainsCursorHand()
    }
    pub fn HasAllProperty(&self) -> bool {
        self.state.HasAllProperty()
    }
    pub fn GetExistingHash(&self) -> u32 {
        self.state.GetExistingHash()
    }
    pub fn ModifiedSinceHashing(&self) -> bool {
        self.state.ModifiedSinceHashing()
    }
    fn SetBit(&mut self, mask: u32, value: bool) {
        let bits = self.state.bits_.get_mut();
        if value {
            *bits |= mask
        } else {
            *bits &= !mask
        }
    }
    fn MayHaveLogicalProperties(&self) -> bool {
        self.state.bits_.load(Ordering::Relaxed)
            & CSSPropertyValueSetState::MayHaveLogicalPropertiesMask
            != 0
    }
    // cpp: css_property_value_set.cc:182-194,900-918
    pub fn FindPropertyIndex<'a>(&self, key: impl Into<PropertyKey<'a>>) -> i32 {
        let key = key.into();
        if self.IsMutable() {
            self.properties.iter().position(|p| key.Matches(p))
        } else {
            self.properties.iter().rposition(|p| key.Matches(p))
        }
        .map_or(-1, |n| n as i32)
    }
    pub fn HasProperty(&self, id: CSSPropertyID) -> bool {
        self.FindPropertyIndex(id) != -1
    }
    // cpp: css_property_value_set.cc:327-350
    pub fn GetPropertyCSSValue<'a>(&self, key: impl Into<PropertyKey<'a>>) -> Option<&CSSValue> {
        let i = self.FindPropertyIndex(key);
        if i < 0 {
            None
        } else {
            Some(self.PropertyAt(i as usize).Value())
        }
    }
    pub fn GetPropertyValueRef<'a>(
        &self,
        key: impl Into<PropertyKey<'a>>,
    ) -> Option<ValueRef> {
        let i = self.FindPropertyIndex(key);
        if i < 0 {
            None
        } else {
            Some(self.PropertyAt(i as usize).ValueRef())
        }
    }
    pub fn GetPropertyCSSValueWithHint(&self, name: &AtomicString, index: usize) -> &CSSValue {
        debug_assert_eq!(name, self.PropertyAt(index).Name().RegisteredName());
        self.PropertyAt(index).Value()
    }
    // cpp: css_property_value_set.cc:231-276
    fn SerializeShorthand(&self, key: PropertyKey<'_>) -> String {
        let id = match key {
            PropertyKey::Property(id) => id,
            _ => return String::default(),
        };
        if id == CSSPropertyID::kAll {
            if !self.HasAllProperty() {
                return String::from("");
            }
            let i = self.FindPropertyIndex(id) as usize;
            let all = self.PropertyAt(i);
            for p in &self.properties[i + 1..] {
                if p.IsAffectedByAll() && all.Value() != p.Value() {
                    return String::from("");
                }
            }
            return all.Value().CssText();
        }
        if ShorthandForProperty(id).is_empty() {
            return String::default();
        }
        StylePropertySerializer::new(self).SerializeShorthand(id)
    }
    // cpp: css_property_value_set.cc:290-323
    pub fn GetPropertyValue<'a>(&self, key: impl Into<PropertyKey<'a>>) -> String {
        let key = key.into();
        let text = self.SerializeShorthand(key);
        if !text.IsNull() {
            return text;
        }
        if self.HasAllProperty() && key.IsAffectedByAll() {
            let i = self.FindPropertyIndex(CSSPropertyID::kAll);
            if self.FindPropertyIndex(key) < i {
                return self.PropertyAt(i as usize).Value().CssText();
            }
        }
        self.GetPropertyCSSValue(key)
            .map_or_else(|| String::from(""), CSSValue::CssText)
    }
    pub fn GetPropertyValueWithHint(&self, name: &AtomicString, index: usize) -> String {
        self.GetPropertyCSSValueWithHint(name, index).CssText()
    }
    // cpp: css_property_value_set.cc:429-462
    pub fn PropertyIsImportant<'a>(&self, key: impl Into<PropertyKey<'a>>) -> bool {
        let key = key.into();
        let i = self.FindPropertyIndex(key);
        if i != -1 {
            self.PropertyAt(i as usize).IsImportant()
        } else {
            self.ShorthandIsImportant(key)
        }
    }
    pub fn PropertyIsImportantWithHint(&self, name: &AtomicString, index: usize) -> bool {
        debug_assert_eq!(name, self.PropertyAt(index).Name().RegisteredName());
        self.PropertyAt(index).IsImportant()
    }
    pub fn ShorthandIsImportant<'a>(&self, key: impl Into<PropertyKey<'a>>) -> bool {
        let id = match key.into() {
            PropertyKey::Property(id) => id,
            _ => return false,
        };
        let longhands = ShorthandForProperty(id);
        !longhands.is_empty() && longhands.into_iter().all(|id| self.PropertyIsImportant(id))
    }
    // cpp: css_property_value_set.cc:464-482
    pub fn GetPropertyShorthand(&self, id: CSSPropertyID) -> CSSPropertyID {
        let i = self.FindPropertyIndex(id);
        if i == -1 {
            CSSPropertyID::kInvalid
        } else {
            self.PropertyAt(i as usize).ShorthandID()
        }
    }
    pub fn IsPropertyImplicit(&self, id: CSSPropertyID) -> bool {
        let i = self.FindPropertyIndex(id);
        i != -1 && self.PropertyAt(i as usize).IsImplicit()
    }
    // cpp: css_property_value_set.cc:75-94; hash_traits.h:396-401
    pub fn ComputeHash(&self) -> u32 {
        let mut hash = 3141592653;
        for p in &self.properties {
            AddIntToHash(
                &mut hash,
                if p.PropertyID() == CSSPropertyID::kVariable {
                    p.Name().RegisteredName().Hash()
                } else {
                    p.PropertyID() as u32
                },
            );
            AddIntToHash(&mut hash, p.IsImportant() as u32);
            AddIntToHash(&mut hash, p.Value().Hash());
        }
        if hash == HASH_EMPTY_VALUE || hash == HASH_DELETED_VALUE {
            1
        } else {
            hash
        }
    }
    // cpp: css_property_value_set.h:198-218
    pub fn GetHash(&self) -> u32 {
        if self.state.hash_.get() == HASH_EMPTY_VALUE {
            self.state.hash_.set(self.ComputeHash());
        }
        self.state.hash_.get()
    }
    pub fn Equals(&self, other: &Self) -> bool {
        std::ptr::eq(self, other) || self.Properties() == other.Properties()
    }
    // cpp: css_property_value_set.cc:699-716
    pub fn AsText(&self) -> String {
        StylePropertySerializer::new(self).AsText()
    }
    pub fn HasFailedOrCanceledSubresources(&self) -> bool {
        self.properties
            .iter()
            .any(|p| p.Value().HasFailedOrCanceledSubresources())
    }
    // cpp: css_property_value_set.cc:807-826
    pub fn PropertyMatches(&self, id: CSSPropertyID, value: &CSSValue) -> bool {
        let i = self.FindPropertyIndex(id);
        i != -1 && self.PropertyAt(i as usize).Value() == value
    }
    pub fn ShorthandPropertyMatches(&self, id: CSSPropertyID, style: &Self) -> bool {
        let text = StylePropertySerializer::new(style).SerializeShorthand(id);
        !text.empty() && text == self.SerializeShorthand(PropertyKey::Property(id))
    }
    pub fn ShorthandPropertyMatchesDeclaration(
        &self,
        id: CSSPropertyID,
        style: &PropertySetCSSStyleDeclaration,
    ) -> bool {
        // PropertySetCSSStyleDeclaration::PropertySet().
        let set = style.properties.borrow();
        self.ShorthandPropertyMatches(id, &set)
    }
    // cpp: css_property_value_set.cc:866-884
    pub fn MutableCopy(&self) -> MutableCSSPropertyValueSet {
        MutableCSSPropertyValueSet::Copy(self)
    }
    pub fn CopyPropertiesInSet(&self, ids: &[CSSPropertyID]) -> MutableCSSPropertyValueSet {
        let properties = ids
            .iter()
            .filter_map(|&id| {
                self.GetPropertyValueRef(id).map(|v| {
                    CSSPropertyValue::new(&CSSPropertyName::new(id), v, false, false, 0, false)
                })
            })
            .collect::<Vec<_>>();
        MutableCSSPropertyValueSet::FromProperties(&properties)
    }
    // cpp: css_property_value_set.cc:61-73. The Rc receiver preserves the
    // source identity return for a set that is already immutable.
    pub fn ImmutableCopyIfNeeded(self: &PropertySetRef) -> PropertySetRef {
        if !self.IsMutable() {
            return self.clone();
        }
        ImmutableCSSPropertyValueSet::CreateIn(self.Properties(), self.CssParserMode(), false, self.properties.allocator())
    }
    // cpp: third_party/blink/renderer/core/css/css_property_value_set.cc:938-945. Allocator representation differs
    // in Rust; sizeof is evaluated on the translated storage representation.
    pub fn AverageSizeInBytes() -> usize {
        std::mem::size_of::<Self>() + 4 * std::mem::size_of::<CSSPropertyValue>()
    }
}

#[allow(non_snake_case)]
impl ImmutableCSSPropertyValueSet {
    // cpp: css_property_value_set.cc:49-59,109-133; h:303-309,333-347
    pub fn Create(
        properties: &[CSSPropertyValue],
        mode: CSSParserMode,
        contains_cursor_hand: bool,
    ) -> PropertySetRef {
        Self::CreateIn(properties, mode, contains_cursor_hand, &Default::default())
    }
    pub fn CreateIn(
        properties: &[CSSPropertyValue],
        mode: CSSParserMode,
        contains_cursor_hand: bool,
        owner: &memory_allocator::MemoryAllocator,
    ) -> PropertySetRef {
        Self::CreateFromVector(properties.to_vec_in(owner.clone()), mode, contains_cursor_hand)
    }
    /// Create over an already-owned property vector (the finished mutable
    /// set of a CSSOM write), adopting its storage instead of copying every
    /// CSSPropertyValue a second time.
    pub fn CreateFromVector(
        properties: Vec<CSSPropertyValue, memory_allocator::MemoryAllocator>,
        mode: CSSParserMode,
        contains_cursor_hand: bool,
    ) -> PropertySetRef {
        debug_assert!(properties.len() <= CSSPropertyValueSetState::kMaxArraySize as usize);
        let mut set = CSSPropertyValueSet {
            state: CSSPropertyValueSetState::ImmutableBase(
                mode,
                properties
                    .len()
                    .try_into()
                    .expect("checked unsigned array size"),
                contains_cursor_hand,
            ),
            properties,
        };
        // The packed array size is capped by the source constructor.
        let size = (set.state.bits_.load(Ordering::Relaxed)
            & CSSPropertyValueSetState::kMaxArraySize) as usize;
        set.properties.truncate(size);
        let has_all = set
            .properties
            .iter()
            .any(|p| p.PropertyID() == CSSPropertyID::kAll);
        set.SetBit(CSSPropertyValueSetState::HasAllMask, has_all);
        let owner = set.properties.allocator().clone();
        Rc::new_in(set, owner)
    }
}

#[allow(non_snake_case)]
impl MutableCSSPropertyValueSet {
    // cpp: css_property_value_set.cc:96-107
    pub fn new(mode: CSSParserMode) -> Self {
        Self::new_in(mode, Default::default())
    }
    pub fn new_in(mode: CSSParserMode, owner: memory_allocator::MemoryAllocator) -> Self {
        Self {
            set: CSSPropertyValueSet {
                state: CSSPropertyValueSetState::MutableBase(mode),
                properties: Vec::new_in(owner),
            },
            cssom_wrapper_: None,
        }
    }
    pub fn IntoShared(self) -> MutablePropertySetRef {
        let owner = self.properties.allocator().clone();
        Rc::new_in(std::cell::RefCell::new(self), owner)
    }
    pub fn FromProperties(properties: &[CSSPropertyValue]) -> Self {
        let mut set = Self::new(CSSParserMode::kHTMLStandardMode);
        for p in properties {
            let logical =
                set.MayHaveLogicalProperties() || kLogicalGroupProperties.Has(p.PropertyID());
            set.SetBit(
                CSSPropertyValueSetState::MayHaveLogicalPropertiesMask,
                logical,
            );
            if p.PropertyID() == CSSPropertyID::kAll {
                set.SetBit(CSSPropertyValueSetState::HasAllMask, true);
            }
            set.properties.push(p.clone());
        }
        set
    }
    // cpp: css_property_value_set.cc:207-229
    pub fn Copy(other: &CSSPropertyValueSet) -> Self {
        let mut set = Self::new(other.CssParserMode());
        set.properties = other.properties.clone();
        let logical = if other.IsMutable() {
            other.MayHaveLogicalProperties()
        } else {
            other
                .properties
                .iter()
                .any(|p| kLogicalGroupProperties.Has(p.PropertyID()))
        };
        set.SetBit(
            CSSPropertyValueSetState::MayHaveLogicalPropertiesMask,
            logical,
        );
        set.SetBit(CSSPropertyValueSetState::HasAllMask, other.HasAllProperty());
        set
    }
    fn InvalidateHashIfComputed(&mut self) {
        InvalidateHashIfComputed(&mut self.state)
    }
    // cpp: css_property_value_set.cc:918-928
    fn FindPropertyPointer<'a>(
        &self,
        key: impl Into<PropertyKey<'a>>,
    ) -> Option<&CSSPropertyValue> {
        let key = key.into();
        self.properties.iter().find(|p| key.Matches(p))
    }
    // cpp: css_property_value_set.cc:793-801
    pub fn FindCSSPropertyWithName(
        &mut self,
        name: &CSSPropertyName,
    ) -> Option<&mut CSSPropertyValue> {
        let index = if name.IsCustomProperty() {
            self.FindPropertyIndex(name.RegisteredName())
        } else {
            self.FindPropertyIndex(name.Id())
        };
        if index < 0 {
            None
        } else {
            Some(&mut self.properties[index as usize])
        }
    }
    // cpp: css_property_value_set.cc:368-385
    fn RemoveShorthandProperty(&mut self, key: PropertyKey<'_>) -> bool {
        let id = match key {
            PropertyKey::Property(id) => id,
            _ => return false,
        };
        if id == CSSPropertyID::kAll {
            self.RemovePropertiesAffectedByAll();
            let i = self.FindPropertyIndex(id);
            return self.RemovePropertyAtIndex(i, None);
        }
        let ids = ShorthandForProperty(id);
        if ids.is_empty() {
            return false;
        }
        self.RemovePropertiesInSet(&ids)
    }
    // cpp: css_property_value_set.cc:387-427
    pub fn RemovePropertyAtIndex(&mut self, index: i32, return_text: Option<&mut String>) -> bool {
        if index == -1 {
            if let Some(text) = return_text {
                *text = String::from("");
            }
            return false;
        }
        let index = index as usize;
        if let Some(text) = return_text {
            *text = self.PropertyAt(index).Value().CssText();
        }
        if self.PropertyAt(index).PropertyID() == CSSPropertyID::kAll {
            self.SetBit(CSSPropertyValueSetState::HasAllMask, false);
        }
        self.properties.remove(index);
        self.InvalidateHashIfComputed();
        true
    }
    pub fn RemoveProperty<'a>(
        &mut self,
        key: impl Into<PropertyKey<'a>>,
        return_text: Option<&mut String>,
    ) -> bool {
        let key = key.into();
        if self.RemoveShorthandProperty(key) {
            if let Some(text) = return_text {
                *text = String::from("");
            }
            return true;
        }
        let i = self.FindPropertyIndex(key);
        self.RemovePropertyAtIndex(i, return_text)
    }
    // cpp: css_property_value_set.cc:554-578
    fn FindInsertionPointForID(&mut self, id: CSSPropertyID) -> Option<usize> {
        let i = self.FindPropertyIndex(id);
        if i == -1 {
            return None;
        }
        let i = i as usize;
        if self.MayHaveLogicalProperties() && CSSProperty::Get(id).IsInLogicalPropertyGroup() {
            for n in (i + 1..self.PropertyCount()).rev() {
                if CSSProperty::Get(id).IsInSameLogicalPropertyGroupWithDifferentMappingLogic(
                    self.PropertyAt(n).PropertyID(),
                ) {
                    self.RemovePropertyAtIndex(i as i32, None);
                    return None;
                }
            }
        }
        Some(i)
    }
    // cpp: css_property_value_set.cc:580-625
    pub fn SetLonghandProperty(&mut self, property: CSSPropertyValue) -> SetResult {
        let id = property.PropertyID();
        debug_assert!(ShorthandForProperty(id).is_empty());
        let i = if id == CSSPropertyID::kVariable {
            let i = self.FindPropertyIndex(property.CustomPropertyName());
            if i < 0 {
                None
            } else {
                Some(i as usize)
            }
        } else {
            if id == CSSPropertyID::kAll {
                self.RemovePropertiesAffectedByAll();
            }
            self.FindInsertionPointForID(id)
        };
        if let Some(i) = i {
            if self.properties[i] == property {
                return SetResult::kUnchanged;
            }
            self.properties[i] = property;
            self.InvalidateHashIfComputed();
            return SetResult::kModifiedExisting;
        }
        let logical = self.MayHaveLogicalProperties() || kLogicalGroupProperties.Has(id);
        self.SetBit(
            CSSPropertyValueSetState::MayHaveLogicalPropertiesMask,
            logical,
        );
        if id == CSSPropertyID::kAll {
            self.SetBit(CSSPropertyValueSetState::HasAllMask, true);
        }
        self.properties.push(property);
        self.InvalidateHashIfComputed();
        SetResult::kChangedPropertySet
    }
    // cpp: css_property_value_set.cc:627-651. This streamlined overload does
    // not remove all-affected properties and does not perform equality checks.
    pub fn SetLonghandPropertyValue(&mut self, id: CSSPropertyID, value: ValueRef) {
        debug_assert!(ShorthandForProperty(id).is_empty());
        let property =
            CSSPropertyValue::new(&CSSPropertyName::new(id), value, false, false, 0, false);
        if let Some(i) = self.FindInsertionPointForID(id) {
            self.properties[i] = property;
        } else {
            let logical = self.MayHaveLogicalProperties() || kLogicalGroupProperties.Has(id);
            self.SetBit(
                CSSPropertyValueSetState::MayHaveLogicalPropertiesMask,
                logical,
            );
            if id == CSSPropertyID::kAll {
                self.SetBit(CSSPropertyValueSetState::HasAllMask, true);
            }
            self.properties.push(property);
        }
        self.InvalidateHashIfComputed();
    }
    // cpp: css_property_value_set.cc:653-660
    pub fn SetLonghandPropertyIdentifier(
        &mut self,
        id: CSSPropertyID,
        identifier: CSSValueID,
        important: bool,
    ) -> SetResult {
        self.SetLonghandProperty(CSSPropertyValue::new(
            &CSSPropertyName::new(id),
            crate::css_values::identifier(identifier),
            important,
            false,
            0,
            false,
        ))
    }
    // cpp: css_property_value_set.cc:522-552
    pub fn SetPropertyName(
        &mut self,
        name: &CSSPropertyName,
        value: ValueRef,
        important: bool,
    ) {
        if name.IsCustomProperty() {
            self.SetLonghandProperty(CSSPropertyValue::new(
                name, value, important, false, 0, false,
            ));
        } else {
            self.SetProperty(name.Id(), value, important);
        }
    }
    pub fn SetProperty(&mut self, id: CSSPropertyID, value: ValueRef, important: bool) {
        debug_assert_ne!(id, CSSPropertyID::kVariable);
        // EditingStyle can synthesize a declaration directly from a tag or a
        // command, without going through the parser's property-name lookup.
        if !style_model::css_registry::CSS_REGISTRY.HasBuiltin(id) {
            return;
        }
        debug_assert_ne!(id, CSSPropertyID::kWhiteSpace);
        let ids = ShorthandForProperty(id);
        if ids.is_empty() {
            self.SetLonghandProperty(CSSPropertyValue::new(
                &CSSPropertyName::new(id),
                value,
                important,
                false,
                0,
                false,
            ));
            return;
        }
        self.RemovePropertiesInSet(&ids);
        for id in ids {
            self.properties.push(CSSPropertyValue::new(
                &CSSPropertyName::new(id),
                value.clone(),
                important,
                false,
                0,
                false,
            ));
        }
        self.InvalidateHashIfComputed();
    }
    // cpp: css_property_value_set.cc:680-697. SetResult is converted to bool
    // exactly as C++: every nonzero result, including kUnchanged, is true.
    pub fn AddParsedProperties(&mut self, properties: &[CSSPropertyValue]) -> SetResult {
        let mut changed = SetResult::kUnchanged;
        self.properties.reserve(properties.len());
        for p in properties {
            changed = changed.max(self.SetLonghandProperty(p.clone()));
        }
        changed
    }
    pub fn AddRespectingCascade(&mut self, p: &CSSPropertyValue) -> bool {
        if !self.PropertyIsImportant(p.PropertyID()) || p.IsImportant() {
            self.SetLonghandProperty(p.clone()) as i32 != 0
        } else {
            false
        }
    }
    // cpp: css_property_value_set.cc:703-708,718-724
    pub fn MergeAndOverrideOnConflict(&mut self, other: &CSSPropertyValueSet) {
        for p in other.Properties() {
            self.SetLonghandProperty(p.clone());
        }
    }
    pub fn Clear(&mut self) {
        self.properties.clear();
        self.InvalidateHashIfComputed();
        self.SetBit(
            CSSPropertyValueSetState::MayHaveLogicalPropertiesMask,
            false,
        );
        self.SetBit(CSSPropertyValueSetState::HasAllMask, false);
    }
    // cpp: css_property_value_set.cc:726-767. retain preserves the source
    // stable in-place compaction order and updates the same all bit.
    pub fn RemovePropertiesInSet(&mut self, ids: &[CSSPropertyID]) -> bool {
        if self.properties.is_empty() {
            return false;
        }
        let old = self.properties.len();
        let mut removed_all = false;
        self.properties.retain(|p| {
            if ids.contains(&p.PropertyID()) {
                removed_all |= p.PropertyID() == CSSPropertyID::kAll;
                false
            } else {
                true
            }
        });
        if removed_all {
            self.SetBit(CSSPropertyValueSetState::HasAllMask, false);
        }
        if self.properties.len() != old {
            self.InvalidateHashIfComputed();
            true
        } else {
            false
        }
    }
    // cpp: css_property_value_set.cc:769-792. Unlike CSSPropertyValue's
    // IsAffectedByAll, this calls CSSProperty::Get even for kVariable.
    pub fn RemovePropertiesAffectedByAll(&mut self) -> bool {
        if self.properties.is_empty() {
            return false;
        }
        let old = self.properties.len();
        self.properties
            .retain(|p| !crate::css_property_value::IsAffectedByAll(p.PropertyID()));
        if self.properties.len() != old {
            self.InvalidateHashIfComputed();
            true
        } else {
            false
        }
    }
    // cpp: css_property_value_set.cc:828-853
    pub fn RemoveEquivalentProperties(&mut self, style: &CSSPropertyValueSet) {
        let old = self.properties.len();
        let mut removed_all = false;
        self.properties.retain(|p| {
            if p.PropertyID() != CSSPropertyID::kVariable
                && style.PropertyMatches(p.PropertyID(), p.Value())
            {
                removed_all |= p.PropertyID() == CSSPropertyID::kAll;
                false
            } else {
                true
            }
        });
        if removed_all {
            self.SetBit(CSSPropertyValueSetState::HasAllMask, false);
        }
        if self.properties.len() != old {
            self.InvalidateHashIfComputed();
        }
    }
    // cpp: css_property_value_set.cc:855-881
    pub fn RemoveEquivalentPropertiesPreservingShorthands(
        &mut self,
        style: &PropertySetCSSStyleDeclaration,
    ) {
        let mut remove = HashSet::new();
        for p in &self.properties {
            let shorthand = p.ShorthandID();
            if shorthand != CSSPropertyID::kInvalid {
                if !remove.contains(&shorthand)
                    && self.ShorthandPropertyMatchesDeclaration(shorthand, style)
                {
                    remove.insert(shorthand);
                }
                continue;
            }
            if style.properties.borrow().PropertyMatches(p.PropertyID(), p.Value()) {
                remove.insert(p.PropertyID());
            }
        }
        for id in remove {
            self.RemoveProperty(id, None);
        }
    }
    /// css_property_value_set.cc:855-881 for the internal
    /// PropertySetCSSStyleDeclaration lane. The original set is borrowed, so
    /// editing does not construct or retain another mutable CSSOM declaration.
    pub fn RemoveEquivalentPropertiesPreservingShorthandsFromSet(
        &mut self,
        style: &CSSPropertyValueSet,
    ) {
        let mut remove = HashSet::new();
        for property in &self.properties {
            let shorthand = property.ShorthandID();
            if shorthand != CSSPropertyID::kInvalid {
                if !remove.contains(&shorthand) && self.ShorthandPropertyMatches(shorthand, style) {
                    remove.insert(shorthand);
                }
                continue;
            }
            if style.PropertyMatches(property.PropertyID(), property.Value()) {
                remove.insert(property.PropertyID());
            }
        }
        for id in remove {
            self.RemoveProperty(id, None);
        }
    }
    // cpp: css_property_value_set.cc:886-899
    pub fn EnsureCSSStyleDeclaration(
        owner: &MutablePropertySetRef,
        context: Option<&Rc<ExecutionContext>>,
    ) -> Rc<PropertySetCSSStyleDeclaration> {
        if let Some(wrapper) = owner
            .borrow()
            .cssom_wrapper_
            .as_ref()
            .and_then(std::rc::Weak::upgrade)
        {
            return wrapper;
        }
        // No mutable property-set borrow spans construction. The declaration
        // owns the very same GC-equivalent Rc, not a copy of its current values.
        let wrapper = PropertySetCSSStyleDeclaration::new(context, owner.clone());
        owner.borrow_mut().cssom_wrapper_ = Some(Rc::downgrade(&wrapper));
        wrapper
    }
    pub fn IntoBase(self) -> CSSPropertyValueSet {
        self.set
    }
    pub fn IntoProperties(self) -> Vec<CSSPropertyValue, memory_allocator::MemoryAllocator> {
        self.set.properties
    }
}

pub type MutablePropertySetRef =
    Rc<std::cell::RefCell<MutableCSSPropertyValueSet>, memory_allocator::MemoryAllocator>;

/// One identity shared by the rule, match result and weak cache key.
/// The handle and its declaration block use the same allocator.
pub type RulePropertySetRef =
    Rc<CSSPropertyValueSetRuleHandle, memory_allocator::MemoryAllocator>;

pub enum CSSPropertyValueSetRuleHandle {
    Immutable(PropertySetRef),
    Mutable(MutablePropertySetRef),
}
#[allow(non_snake_case)]
impl CSSPropertyValueSetRuleHandle {
    pub fn FromImmutable(set: PropertySetRef) -> RulePropertySetRef {
        assert!(!set.IsMutable());
        let owner = Rc::allocator(&set).clone();
        Rc::new_in(Self::Immutable(set), owner)
    }

    // cpp: css_property_value_set.cc:61-73. The rule-layer handle retains
    // identity for immutable stores and snapshots mutable stores.
    pub fn ImmutableCopyIfNeeded(self: &RulePropertySetRef) -> RulePropertySetRef {
        match self.as_ref() {
            Self::Immutable(_) => self.clone(),
            Self::Mutable(set) => {
                let set = set.borrow();
                Self::FromImmutable(ImmutableCSSPropertyValueSet::CreateIn(
                    set.Properties(),
                    set.CssParserMode(),
                    false,
                    set.properties.allocator(),
                ))
            }
        }
    }

    pub fn WithPropertySet<R>(&self, f: impl FnOnce(&CSSPropertyValueSet) -> R) -> R {
        match self {
            Self::Immutable(set) => f(set),
            Self::Mutable(set) => f(&set.borrow()),
        }
    }
}
// Rule-layer ownership of the base Member: Chromium's base pointer can point
// to a mutable subclass; a mutable copy must retain that editable subclass.
// GetPropertyCSSValue clones only the existing GC-equivalent Rc reference.
#[allow(non_snake_case)]
impl CSSPropertyValueSetRuleHandle {
    pub fn IsMutable(&self) -> bool {
        matches!(self, Self::Mutable(_))
    }
    pub fn MutableCopy(&self) -> MutablePropertySetRef {
        let copy = match self {
            Self::Immutable(set) => set.MutableCopy(),
            Self::Mutable(set) => set.borrow().MutableCopy(),
        };
        copy.IntoShared()
    }
    pub fn FromMutable(set: MutablePropertySetRef) -> RulePropertySetRef {
        let owner = Rc::allocator(&set).clone();
        Rc::new_in(Self::Mutable(set), owner)
    }
    pub fn MutablePropertySet(&self) -> Option<MutablePropertySetRef> {
        match self {
            Self::Immutable(_) => None,
            Self::Mutable(set) => Some(set.clone()),
        }
    }
    pub fn GetPropertyCSSValue(&self, id: CSSPropertyID) -> Option<ValueRef> {
        match self {
            Self::Immutable(set) => set.GetPropertyValueRef(id),
            Self::Mutable(set) => set.borrow().GetPropertyValueRef(id),
        }
    }
    pub fn HasFailedOrCanceledSubresources(&self) -> bool {
        match self {
            Self::Immutable(set) => set.HasFailedOrCanceledSubresources(),
            Self::Mutable(set) => set.borrow().HasFailedOrCanceledSubresources(),
        }
    }
}
