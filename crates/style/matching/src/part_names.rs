// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/css/part_names.h:12-31
// cpp: third_party/blink/renderer/core/css/part_names.cc
// Source commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
#![allow(non_snake_case)]

use dom::persistent_document::DOMPartNamesMap;
use foundation::AtomicString;
use std::cell::RefCell;

/// Blink's PartNames: the part names an element exposes to `::part()`, with
/// the `exportparts` maps of its hosts applied lazily.
///
/// PartNames is a set in Blink. A small vector keeps the same membership
/// semantics here and avoids making AtomicString hashing part of matching.
#[derive(Debug, Default)]
pub struct PartNames {
    names: RefCell<Vec<AtomicString>>,
    pending_maps: RefCell<Vec<DOMPartNamesMap>>,
}
impl PartNames {
    // cpp: part_names.cc:22-24 PartNames(const SpaceSplitString&).
    pub fn FromNames(names: impl IntoIterator<Item = AtomicString>) -> Self {
        let mut result = Self::default();
        for name in names {
            if !result.names.get_mut().contains(&name) {
                result.names.get_mut().push(name);
            }
        }
        result
    }
    // cpp: part_names.cc:26-28. Blink queues retained NamesMap references and
    // applies them only when a selector asks Contains(). We retain map values
    // so a cloned collector/checker observes the same pending mapping chain.
    pub fn PushMap(&mut self, map: &DOMPartNamesMap) {
        self.pending_maps.get_mut().push(map.clone());
    }

    // cpp: part_names.cc:30-38 ApplyMap.
    fn ApplyPendingMaps(&self) {
        let pending = std::mem::take(&mut *self.pending_maps.borrow_mut());
        if pending.is_empty() {
            return;
        }
        let mut names = self.names.borrow_mut();
        for map in pending {
            let mut forwarded = Vec::new();
            for name in names.iter() {
                if let Some(values) = map.Get(&name.Utf8()) {
                    for value in values {
                        let value = AtomicString::from_str(value);
                        if !forwarded.contains(&value) {
                            forwarded.push(value);
                        }
                    }
                }
            }
            *names = forwarded;
        }
    }

    // cpp: part_names.cc:40-49 Contains.
    pub fn Contains(&self, name: &AtomicString) -> bool {
        self.ApplyPendingMaps();
        self.names.borrow().contains(name)
    }

    // cpp: part_names.cc:51-53 size.
    pub fn Len(&self) -> usize {
        self.ApplyPendingMaps();
        self.names.borrow().len()
    }

    #[cfg(test)]
    fn NamesForTest(&self) -> Vec<String> {
        self.ApplyPendingMaps();
        self.names.borrow().iter().map(AtomicString::Utf8).collect()
    }
}
impl Clone for PartNames {
    fn clone(&self) -> Self {
        Self {
            names: RefCell::new(self.names.borrow().clone()),
            pending_maps: RefCell::new(self.pending_maps.borrow().clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dom::persistent_document::{DOMAttribute, DOMNamespace};

    #[test]
    fn part_names_apply_retained_export_maps_in_order() {
        let mut owner = dom::DOM::new();
        let d = owner.GetDocumentMut();
        let inner_host = d.CreateElement(
            DOMNamespace::kHTML,
            "x-inner".into(),
            vec![DOMAttribute {
                local_name: "exportparts".into(),
                value: "label: middle, label: badge".into(),
                ..Default::default()
            }],
        );
        let outer_host = d.CreateElement(
            DOMNamespace::kHTML,
            "x-outer".into(),
            vec![DOMAttribute {
                local_name: "exportparts".into(),
                value: "middle: public, badge: public-badge".into(),
                ..Default::default()
            }],
        );
        let mut names = PartNames::FromNames([AtomicString::from_str("label")]);
        names.PushMap(d.PartNamesMap(inner_host).unwrap());
        names.PushMap(d.PartNamesMap(outer_host).unwrap());

        assert!(names.Contains(&AtomicString::from_str("public")));
        assert!(names.Contains(&AtomicString::from_str("public-badge")));
        assert!(!names.Contains(&AtomicString::from_str("label")));
        assert_eq!(names.NamesForTest(), vec!["public", "public-badge"]);
    }
}
