// Copyright 1999-2013 the Chromium authors and contributors.
// GNU Library General Public License version 2 or later; see COPYING.LIB.
// cpp: third_party/blink/renderer/core/css/resolver/matched_properties_cache.h
// cpp: third_party/blink/renderer/core/css/resolver/matched_properties_cache.cc
// The existing MatchResult/MatchedProperties, CSSPropertyValueSet, mixin
// bindings, ComputedStyle/Builder and StyleResolverState are used directly.
// Keys hold weak references to the original property storage; entries hold
// Persistent roots to actual GC ComputedStyles. No alternate property model,
// default style or backend implementation is supplied.

// Source ledger: physical counts all source lines. Effective removes blank and
// comment-only lines but retains delimiters/declarations and preprocessing.
// mapped + omitted + pending = effective; Rust adapters do not inflate counts.
//                         physical effective mapped omitted pending
// Complete source h:          216       132     82      50       0
// Complete source cc:         535       346    297      49       0
// Complete source total:      751       478    379      99       0
// Production h:45-201 and cc:50-409,418-521 are fully mapped, except the
// boilerplate/debug/metrics listed below. Default ctor cc:86 maps to new().
// Omitted h:24-39 (includes/guards/namespace),41-43 (forwards),47,60,62,
// 120,122,129,131,139-143,171 (allocation/access/friend annotations),92-97,
// 113,169 (GC Trace),124-126 (deleted-copy/debug destructor),204,206-212
// (debug stream/VectorTraits),214,216 (namespace/guard).
// Omitted cc:31-48 (includes/namespace),52,54-59,245-246,273,504 (debug),
// 304-308 (metrics),411-416 (GC Trace),523-535 (debug stream/namespace).
// Non-null bucket values encode the source's in-construction nullptr guards:
// Rust constructs a complete bucket before inserting it, so a partially
// constructed bucket cannot be observed by Find/Clear/weak cleanup.
// Explicit weak cleanup retains the 500-entry limit, 300-entry LRU target,
// virtual clock wrapping and mutation/liveness checks from the source.

#![allow(non_snake_case)]

use super::match_result::{
    MatchResult, MatchedProperties, MatchedPropertiesData, MatchedPropertySet,
    MixinParameterBindings,
};
use super::style_resolver_state::ComputedStyleHandle;
use foundation::{HashInts, TrustedIdentityBuildHasher};
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use layout_style::style::computed_style_constants::PseudoId;
use layout_style::style::computed_style_initial_values::ComputedStyleInitialValues;
use memory_allocator::MemoryAllocator;
use std::cell::Cell;
use std::rc::{Rc, Weak};
// cpp: matched_properties_cache.h:52-57
pub struct CachedMatchedPropertiesKey {
    properties: Weak<dyn MatchedPropertySet, MemoryAllocator>,
    mixin_parameter_bindings: style_model::css_module_storage!(Mixins, Option<Weak<MixinParameterBindings>>),
    data: MatchedPropertiesData,
}
impl CachedMatchedPropertiesKey {
    fn new(property: &MatchedProperties) -> Self {
        Self {
            properties: Rc::downgrade(&property.properties),
            mixin_parameter_bindings: std::array::from_fn(|_| {
                property.MixinBindings().map(Rc::downgrade)
            }),
            data: property.data_,
        }
    }
}
// cpp: matched_properties_cache.h:59-90. Entry is a GarbageCollected object
// in Blink: Find hands the caller the cached entry itself
// (matched_properties_cache.cc:98-234 returns `const CachedMatchedProperties::
// Entry*`), so a hit shares the entry's ComputedStyle and data instead of
// copying them. `last_used` is the entry's mutable LRU stamp.
pub struct Entry<E, D = ()> {
    pub computed_style: ComputedStyleHandle,
    pub parent_computed_style: ComputedStyleHandle,
    pub layout_parent_style: ComputedStyleHandle,
    pub originating_element_computed_style: Option<ComputedStyleHandle>,
    pub element_type: E,
    pub last_used: Cell<u32>,
    /// Typed computed-style data retained outside the computed style style owner.
    /// Eviction and weak-key cleanup release it with the source cache entry.
    pub additional_data: D,
}
// cpp: matched_properties_cache.h:45-57,98-117
pub type EntryRef<E, D = ()> = Rc<Entry<E, D>, MemoryAllocator>;

pub struct CachedMatchedProperties<E, D = ()> {
    pub matched_properties: Vec<CachedMatchedPropertiesKey, MemoryAllocator>,
    pub entries: Vec<EntryRef<E, D>, MemoryAllocator>,
}
impl<E, D> CachedMatchedProperties<E, D> {
    // cpp: matched_properties_cache.cc:64-79
    fn new(entry: EntryRef<E, D>, properties: &[MatchedProperties]) -> Self {
        let owner = Rc::allocator(&entry);
        let mut matched_properties = Vec::with_capacity_in(properties.len(), owner.clone());
        matched_properties.extend(properties.iter().map(CachedMatchedPropertiesKey::new));
        let mut entries = Vec::with_capacity_in(1, owner.clone());
        entries.push(entry);
        Self { matched_properties, entries }
    }
    // cpp: matched_properties_cache.cc:81-84
    pub fn Clear(&mut self) {
        self.matched_properties.clear();
        self.entries.clear();
    }
    // cpp: matched_properties_cache.cc:236-269
    pub fn CorrespondsTo(&self, lookup: &[MatchedProperties]) -> bool {
        if lookup.len() != self.matched_properties.len() {
            return false;
        }
        for (lookup, cached) in lookup.iter().zip(&self.matched_properties) {
            let Some(properties) = cached.properties.upgrade() else {
                return false;
            };
            if properties.ModifiedSinceHashing()
                || !lookup.properties.Equals(properties.as_ref())
                || lookup.data_ != cached.data
            {
                return false;
            }
            match (
                lookup.MixinBindings(),
                cached.mixin_parameter_bindings.first().and_then(Option::as_ref),
            ) {
                (None, None) => (),
                (Some(lookup), Some(cached)) => {
                    let Some(cached) = cached.upgrade() else {
                        return false;
                    };
                    if !Rc::ptr_eq(lookup, &cached) && !lookup.Equals(cached.as_ref()) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }
    // cpp: matched_properties_cache.cc:271-279
    pub fn RefreshKey(&mut self, lookup: &[MatchedProperties]) {
        for (lookup, cached) in lookup.iter().zip(&mut self.matched_properties) {
            cached.properties = Rc::downgrade(&lookup.properties);
            if let Some(slot) = cached.mixin_parameter_bindings.first_mut() {
                *slot = lookup.MixinBindings().map(Rc::downgrade);
            }
        }
    }
    // cpp: matched_properties_cache.cc:418-429
    fn ShouldRemoveMPCEntry(&self) -> bool {
        self.matched_properties.iter().any(|key| {
            key.properties
                .upgrade()
                .is_none_or(|properties| properties.ModifiedSinceHashing())
                || key
                    .mixin_parameter_bindings
                    .first()
                    .and_then(Option::as_ref)
                    .is_some_and(|bindings| bindings.upgrade().is_none())
        })
    }
}
// cpp: matched_properties_cache.h:128-149
pub struct AdditionalHash {
    pub hash: u32,
}
// cpp: matched_properties_cache.h:128-149. A stack-only view of the
// element's MatchResult and its hash; StyleResolver keeps the hash
// (`GetHash`) between Find and Add and rebuilds the view over the same
// MatchResult (`WithHash`), so the MatchResult is never copied.
pub struct Key<'a> {
    result_: &'a MatchResult,
    hash_: u32,
}
impl<'a> Key<'a> {
    pub fn GetHash(&self) -> u32 {
        self.hash_
    }
    // cpp: matched_properties_cache.cc:88-96
    pub fn new(result: &'a MatchResult, additional: AdditionalHash) -> Self {
        Self {
            result_: result,
            hash_: if result.IsCacheable() {
                ComputeMatchedPropertiesHash(result, additional.hash)
            } else {
                0
            },
        }
    }
    // The unsigned-hash constructor is also the source's test/debug entry.
    pub fn WithHash(result: &'a MatchResult, hash: u32) -> Self {
        Self {
            result_: result,
            hash_: hash,
        }
    }
    pub fn IsCacheable(&self) -> bool {
        self.result_.IsCacheable()
    }
}
// cpp: matched_properties_cache.cc:50-62
fn ComputeMatchedPropertiesHash(result: &MatchResult, additional_hash: u32) -> u32 {
    // Serialize the exact initialized 12-byte MatchedPropertiesHash layout,
    // avoiding unsafe reads of Rust padding. The Data representation is the
    // existing MatchResult's eight-byte source layout, including padding.
    // Blink hashes the MatchedPropertiesHash vector's storage in place
    // (matched_properties_cache.cc:50-62); serialize it into a stack buffer
    // for the usual element (at most 64 matched declaration blocks) instead
    // of a heap Vec per lookup.
    let hashes = result.GetMatchedPropertiesHash();
    const kEntryBytes: usize = 12;
    const kInlineEntries: usize = 64;
    let mut inline = [0u8; kEntryBytes * kInlineEntries];
    let mut heap = Vec::new();
    let bytes: &mut [u8] = if hashes.len() <= kInlineEntries {
        &mut inline[..hashes.len() * kEntryBytes]
    } else {
        heap.resize(hashes.len() * kEntryBytes, 0);
        &mut heap
    };
    for (entry, out) in hashes.iter().zip(bytes.chunks_exact_mut(kEntryBytes)) {
        out[0..4].copy_from_slice(&entry.hash.to_ne_bytes());
        let data = entry.data;
        out[4..6].copy_from_slice(&data.tree_order.to_ne_bytes());
        out[6] = data.link_match_type()
            | (data.valid_property_filter() << 2)
            | ((data.is_inline_style() as u8) << 6)
            | ((data.is_try_style() as u8) << 7);
        out[7] = data.origin as u8;
        out[8..10].copy_from_slice(&data.layer_order.to_ne_bytes());
        out[10] = data.is_try_tactics_style as u8;
        out[11] = data.padding;
    }
    let hash = HashInts(
        foundation::rapidhash::rapidhash(bytes) as u32,
        additional_hash,
    );
    // cpp: platform/wtf/hash_traits.h:396-401, EnsureValidHash.
    if hash == 0 || hash == u32::MAX {
        1
    } else {
        hash
    }
}
// Persistent is the existing GC root; a non-null root ensures the reference
// remains live while the cache/state owns it. No unrooted style escapes here.
fn style(handle: &ComputedStyleHandle) -> &ComputedStyle {
    let pointer = handle.Get();
    assert!(!pointer.is_null(), "cache style roots must be non-null");
    unsafe { &*pointer }
}
// cpp: matched_properties_cache.h:119-201
pub struct MatchedPropertiesCache<E, D = ()> {
    // cpp: matched_properties_cache.h HashMap<unsigned, ..., AlreadyHashedTraits>:
    // the key is already the MatchedProperties hash, so it is not rehashed with
    // SipHash.
    cache_: std::collections::HashMap<
        u32, CachedMatchedProperties<E, D>, TrustedIdentityBuildHasher, MemoryAllocator,
    >,
    owner: MemoryAllocator,
    cache_entries_: u32,
    clock_: u32,
}
impl<E: Eq, D: Clone + Default> Default for MatchedPropertiesCache<E, D> {
    fn default() -> Self {
        Self::new()
    }
}
impl<E: Eq, D: Clone + Default> MatchedPropertiesCache<E, D> {
    // cpp: matched_properties_cache.cc:86
    pub fn new() -> Self {
        Self::new_in(Default::default())
    }

    pub fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            cache_: std::collections::HashMap::with_hasher_in(Default::default(), owner.clone()),
            owner,
            cache_entries_: 0,
            clock_: 0,
        }
    }
    /// cpp: matched_properties_cache.cc:98-234 (Find), with the already-retained
    /// StyleResolverState inputs passed explicitly.  This keeps the production
    /// StyleEngine boundary typed without introducing a second cache model.
    pub fn FindForNonHighlightWithStyles(
        &mut self,
        key: &Key<'_>,
        element_type: &E,
        style_type: PseudoId,
        parent: &ComputedStyleHandle,
        layout_parent: &ComputedStyleHandle,
        is_at_shadow_boundary: bool,
        is_style_adjusted: impl Fn(&E) -> bool,
        is_cache_compatible: impl Fn(
            &ComputedStyle,
            &ComputedStyle,
            &ComputedStyle,
            &ComputedStyle,
        ) -> bool,
    ) -> Option<EntryRef<E, D>> {
        self.FindForNonHighlightWithStylesAndData(
            key,
            element_type,
            style_type,
            parent,
            layout_parent,
            is_at_shadow_boundary,
            is_style_adjusted,
            |_| true,
            is_cache_compatible,
        )
    }
    pub fn FindForNonHighlightWithStylesAndData(
        &mut self,
        key: &Key<'_>,
        element_type: &E,
        style_type: PseudoId,
        parent: &ComputedStyleHandle,
        layout_parent: &ComputedStyleHandle,
        is_at_shadow_boundary: bool,
        is_style_adjusted: impl Fn(&E) -> bool,
        inherited_data_equal: impl Fn(&D) -> bool,
        is_cache_compatible: impl Fn(
            &ComputedStyle,
            &ComputedStyle,
            &ComputedStyle,
            &ComputedStyle,
        ) -> bool,
    ) -> Option<EntryRef<E, D>> {
        let item = self.cache_.get(&key.hash_)?;
        if !item.CorrespondsTo(key.result_.GetMatchedProperties()) {
            self.cache_entries_ = self.cache_entries_.wrapping_sub(item.entries.len() as u32);
            self.cache_.remove(&key.hash_);
            return None;
        }
        let parent_style = style(parent);
        let item = self
            .cache_
            .get_mut(&key.hash_)
            .expect("bucket remains present");
        let mut hit = None;
        for index in (0..item.entries.len()).rev() {
            let entry = &item.entries[index];
            if !inherited_data_equal(&entry.additional_data) {
                continue;
            }
            let adjusted = is_style_adjusted(&entry.element_type);
            if adjusted && *element_type != entry.element_type {
                continue;
            }
            if entry.originating_element_computed_style.is_some() {
                continue;
            }
            let cached_parent = style(&entry.parent_computed_style);
            if !parent_style.InheritedEqualIncludingInheritedVariables(cached_parent) {
                continue;
            }
            if adjusted
                && (style_type != style(&entry.computed_style).StyleType()
                    || !is_cache_compatible(
                        parent_style,
                        style(layout_parent),
                        cached_parent,
                        style(&entry.layout_parent_style),
                    ))
            {
                continue;
            }
            if style(&entry.computed_style).HasExplicitInheritance()
                && parent.Get() != entry.parent_computed_style.Get()
                && !parent_style.NonInheritedEqual(cached_parent)
            {
                continue;
            }
            if is_at_shadow_boundary
                && cached_parent.UserModify() != ComputedStyleInitialValues::InitialUserModify()
            {
                continue;
            }
            if cached_parent.IsEnsuredInDisplayNone() && !parent_style.IsEnsuredInDisplayNone() {
                continue;
            }
            hit = Some(index);
            break;
        }
        let index = hit?;
        item.entries[index].last_used.set(self.clock_);
        self.clock_ = self.clock_.wrapping_add(1);
        item.RefreshKey(key.result_.GetMatchedProperties());
        Some(Rc::clone(&item.entries[index]))
    }
    // cpp: matched_properties_cache.cc:281-309
    pub fn Add(
        &mut self,
        key: &Key<'_>,
        element_type: E,
        computed_style: ComputedStyleHandle,
        parent_computed_style: ComputedStyleHandle,
        layout_parent_style: ComputedStyleHandle,
        originating_element_computed_style: Option<ComputedStyleHandle>,
    ) {
        self.AddWithData(
            key,
            element_type,
            computed_style,
            parent_computed_style,
            layout_parent_style,
            originating_element_computed_style,
            D::default(),
        );
    }
    // cpp: matched_properties_cache.cc:281-309, with the entry's typed
    // side-table data (see Entry::additional_data).
    pub fn AddWithData(
        &mut self,
        key: &Key<'_>,
        element_type: E,
        computed_style: ComputedStyleHandle,
        parent_computed_style: ComputedStyleHandle,
        layout_parent_style: ComputedStyleHandle,
        originating_element_computed_style: Option<ComputedStyleHandle>,
        additional_data: D,
    ) {
        let entry = Entry {
            computed_style,
            parent_computed_style,
            layout_parent_style,
            originating_element_computed_style,
            element_type,
            last_used: Cell::new(self.clock_),
            additional_data,
        };
        self.clock_ = self.clock_.wrapping_add(1);
        let entry = Rc::new_in(entry, self.owner.clone());
        match self.cache_.entry(key.hash_) {
            std::collections::hash_map::Entry::Vacant(bucket) => {
                bucket.insert(CachedMatchedProperties::new(
                    entry,
                    key.result_.GetMatchedProperties(),
                ));
            }
            std::collections::hash_map::Entry::Occupied(mut bucket) => {
                bucket.get_mut().entries.push(entry);
            }
        }
        self.cache_entries_ = self.cache_entries_.wrapping_add(1);
    }
    // cpp: matched_properties_cache.cc:311-322
    pub fn Clear(&mut self) {
        for entry in self.cache_.values_mut() {
            entry.Clear();
        }
        self.cache_.clear();
        self.cache_entries_ = 0;
    }
    // cpp: matched_properties_cache.cc:324-328
    pub fn ClearViewportDependent(&mut self) {
        self.EraseEntriesIf(|entry| style(&entry.computed_style).HasViewportUnits());
    }
    // cpp: matched_properties_cache.cc:330-367
    pub fn IsStyleCacheable(builder: &ComputedStyleBuilder) -> bool {
        if builder.HasAttrFunction() {
            return false;
        }
        if builder.Zoom() != ComputedStyleInitialValues::InitialZoom() {
            return false;
        }
        if builder.HasContainerRelativeValue() {
            return false;
        }
        if builder.HasAnchorFunctions() {
            return false;
        }
        if builder.HasSiblingFunctions() {
            return false;
        }
        if builder.AffectedByFunctionalMedia() || builder.AffectedByFunctionalNavigation() {
            return false;
        }
        if builder.HasElementDependentRandomFunctions() {
            return false;
        }
        true
    }
    // cpp: matched_properties_cache.cc:433-451
    fn EraseEntriesIf(&mut self, mut predicate: impl FnMut(&Entry<E, D>) -> bool) {
        self.cache_.retain(|_, item| {
            let before = item.entries.len();
            item.entries.retain(|entry| !predicate(&**entry));
            self.cache_entries_ = self
                .cache_entries_
                .wrapping_sub((before - item.entries.len()) as u32);
            !item.entries.is_empty()
        });
    }
    // cpp: matched_properties_cache.cc:453-521 (kCacheLimit). The weak
    // callback prunes least-recently-used entries once the cache holds more
    // entries than this; dead entries below the limit wait for the next one.
    pub fn ExceedsCacheLimit(&self) -> bool {
        const CACHE_LIMIT: u32 = 500;
        self.cache_entries_ > CACHE_LIMIT
    }
    /// cpp: MatchedPropertiesCache::RemoveCachedMatchedPropertiesWithDeadEntries
    /// runs from Oilpan weak processing, not from every style update. Its
    /// Rust equivalent runs when matched declaration owners were released
    /// (the active RuleSets changed) or the cache exceeds its size limit;
    /// lookups already reject an entry whose declarations died or mutated.
    pub fn CleanAtWeakProcessingPoint(&mut self, owners_released: bool) {
        if owners_released || self.ExceedsCacheLimit() {
            static PROFILE_RULES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let _trace = (*PROFILE_RULES.get_or_init(|| {
                std::env::var_os("BROWSER_PROFILE_STYLE_RULES").is_some_and(|value| value == "1")
            }))
            .then(|| {
                browser_tracing::span("style_resolve", "StyleResolver.CleanMatchedPropertiesCache")
            });
            self.CleanMatchedPropertiesCache();
        }
    }
    // cpp: matched_properties_cache.cc:453-521
    // Existing Rc-backed MatchResult property storage supplies liveness through
    // Weak::upgrade. The engine invokes this at its weak-cleanup point; Find
    // also rejects expired or mutated keys before touching cached styles.
    pub fn CleanMatchedPropertiesCache(&mut self) {
        const PRUNE_TARGET: usize = 300;
        if !self.ExceedsCacheLimit() {
            self.cache_.retain(|_, item| {
                if item.ShouldRemoveMPCEntry() {
                    self.cache_entries_ =
                        self.cache_entries_.wrapping_sub(item.entries.len() as u32);
                    false
                } else {
                    true
                }
            });
            return;
        }
        let mut live_entries = Vec::with_capacity(self.cache_entries_ as usize);
        self.cache_.retain(|_, item| {
            if item.ShouldRemoveMPCEntry() {
                self.cache_entries_ = self.cache_entries_.wrapping_sub(item.entries.len() as u32);
                false
            } else {
                live_entries.extend(item.entries.iter().map(|entry| entry.last_used.get()));
                true
            }
        });
        if live_entries.len() > PRUNE_TARGET {
            let cutoff_index = live_entries.len() - PRUNE_TARGET - 1;
            live_entries.select_nth_unstable(cutoff_index);
            let cutoff = live_entries[cutoff_index];
            self.EraseEntriesIf(|entry| entry.last_used.get() <= cutoff);
        }
    }
}
