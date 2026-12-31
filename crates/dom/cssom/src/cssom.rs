#![allow(non_snake_case)]

use crate::CSSStyleSheet;
use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
};

pub enum CSSOMMutation<Owner = ()> {
    AddStyleSheet {
        sheet: CSSStyleSheet,
        detached_owner: Option<Owner>,
    },
}

pub enum CSSOMEvent {
    StyleSheetChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSOMAdoptionError {
    StyleSheetHasNoIdentity,
    StyleSheetHasOwnerNode,
    UnknownConstructedStyleSheet,
    InvalidTreeScope,
}

// The public StyleSheetList is live. A JS reference instead names one
// CSSStyleSheet, including after LinkStyle::ClearSheet has detached it.
enum WrappedSheet {
    Attached(usize),
    Detached(Box<CSSStyleSheet>),
}

/// The document-owned, authoritative stylesheet collection. The owner key is
/// supplied by DOM without making CSSOM depend on DOM or the layout assembly.
/// This ownership follows Document::style_engine_ and
/// StyleEngine::document_style_sheet_collection_ in Blink.
pub struct CSSOM<Owner: Eq + Hash = ()> {
    style_sheets: Vec<CSSStyleSheet>,
    style_sheet_owners: HashSet<u64>,
    wrapped_owners: HashMap<u64, usize>,
    wrappers: Vec<WrappedSheet>,
    detached_style_sheets: HashMap<Owner, Vec<CSSStyleSheet>>,
    // cpp: tree_scope.h:182-190; css_style_sheet.h:200-203,321.
    // Constructed sheets belong to their constructor Document (this CSSOM
    // instance) and may be referenced, in order and with multiplicity, by any
    // Document/ShadowRoot TreeScope owned by that Document.
    constructed_style_sheets: HashMap<u64, CSSStyleSheet>,
    adopted_style_sheet_ids: HashMap<Owner, Vec<u64>>,
    generation: u64,
    /// A sheet carries CSSOM rule edits not committed yet
    /// (CSSStyleSheet::DidMutate -> StyleEngine::SetNeedsActiveStyleUpdate).
    pending_edits: style_values::css_module_storage!(CSSOMEditing, bool),
}

impl<Owner: Eq + Hash> Default for CSSOM<Owner> {
    fn default() -> Self {
        Self {
            style_sheets: Vec::new(),
            style_sheet_owners: HashSet::new(),
            wrapped_owners: HashMap::new(),
            wrappers: Vec::new(),
            detached_style_sheets: HashMap::new(),
            constructed_style_sheets: HashMap::new(),
            adopted_style_sheet_ids: HashMap::new(),
            generation: 0,
            pending_edits: Default::default(),
        }
    }
}

impl<Owner: Eq + Hash> CSSOM<Owner> {
    /// The wrapper key is independent of the position in the live collection.
    pub fn WrapStyleSheet(&mut self, position: usize) -> usize {
        let owner = self.style_sheets[position].owner_node_id;
        debug_assert_ne!(owner, 0);
        *self.wrapped_owners.entry(owner).or_insert_with(|| {
            let key = self.wrappers.len();
            self.wrappers.push(WrappedSheet::Attached(position));
            key
        })
    }

    pub fn WrappedStyleSheet(&self, key: usize) -> Option<&CSSStyleSheet> {
        match self.wrappers.get(key)? {
            WrappedSheet::Attached(position) => self.style_sheets.get(*position),
            WrappedSheet::Detached(sheet) => Some(sheet),
        }
    }

    pub fn WrappedStyleSheetMut(&mut self, key: usize) -> Option<&mut CSSStyleSheet> {
        match self.wrappers.get_mut(key)? {
            WrappedSheet::Attached(position) => self.style_sheets.get_mut(*position),
            WrappedSheet::Detached(sheet) => Some(sheet),
        }
    }

    /// StyleElement::ClearSheet (style_element.cc:170-187). A new sheet
    /// for the same element must not replace an already exposed object.
    pub fn ClearWrappedOwnerNode(&mut self, owner: u64) {
        if self.wrapped_owners.contains_key(&owner) {
            self.ClearOwnerNode(owner);
        }
    }

    /// cpp: core/html/link_style.cc:171-175,401-409 and
    /// core/css/css_style_sheet.cc:414-422. Release the collection's
    /// reference. Only an exposed wrapper still needs the detached sheet.
    pub fn ClearOwnerNode(&mut self, owner: u64) {
        if !self.style_sheet_owners.remove(&owner) {
            return;
        }
        let position = self.style_sheets.iter().position(|s| s.owner_node_id == owner)
            .expect("registered stylesheet owner");
        let mut sheet = self.style_sheets.remove(position);
        if let Some(key) = self.wrapped_owners.remove(&owner) {
            sheet.owner_node_id = 0;
            self.wrappers[key] = WrappedSheet::Detached(Box::new(sheet));
        }
        if !self.wrapped_owners.is_empty() {
            for (i, next) in self.style_sheets.iter().enumerate().skip(position) {
                if let Some(&key) = self.wrapped_owners.get(&next.owner_node_id) {
                    self.wrappers[key] = WrappedSheet::Attached(i);
                }
            }
        }
        self.generation += 1;
    }

    pub fn Generation(&self) -> u64 {
        self.generation
    }

    pub fn GetStyleSheets(&self, owner: Option<&Owner>) -> &[CSSStyleSheet] {
        match owner {
            None => &self.style_sheets,
            Some(owner) => self
                .detached_style_sheets
                .get(owner)
                .map_or(&[], Vec::as_slice),
        }
    }

    /// Tests membership in the document-owned candidate collection without
    /// enumerating unrelated sheets. Detached Document collections are separate.
    pub fn HasStyleSheetForOwner(&self, owner_node_id: u64) -> bool {
        self.style_sheet_owners.contains(&owner_node_id)
    }

    pub fn HasAdoptedStyleSheets(&self, scope: &Owner) -> bool {
        self.adopted_style_sheet_ids.contains_key(scope)
    }

    /// Registers the backing created by `new CSSStyleSheet()` in this
    /// Document. Registration does not activate the sheet; TreeScope adoption
    /// is a separate ordered relation below.
    pub fn RegisterConstructedStyleSheet(
        &mut self,
        sheet: CSSStyleSheet,
    ) -> Result<bool, CSSOMAdoptionError> {
        if sheet.owner_node_id != 0 {
            return Err(CSSOMAdoptionError::StyleSheetHasOwnerNode);
        }
        let identity = sheet.Identity();
        if identity == 0 {
            return Err(CSSOMAdoptionError::StyleSheetHasNoIdentity);
        }
        let changed = self
            .constructed_style_sheets
            .get(&identity)
            .is_none_or(|existing| existing != &sheet);
        if changed {
            self.constructed_style_sheets.insert(identity, sheet);
        }
        Ok(changed)
    }

    pub fn GetConstructedStyleSheet(&self, identity: u64) -> Option<&CSSStyleSheet> {
        self.constructed_style_sheets.get(&identity)
    }

    /// The sheets of `owner`'s collection, for CSSOM rule edits applied in
    /// place (`CSSStyleSheet::AttachLiveEdits`); nothing else changes here.
    pub fn GetStyleSheetsMut(&mut self, owner: Option<&Owner>) -> &mut [CSSStyleSheet] {
        match owner {
            None => &mut self.style_sheets,
            Some(owner) => match self.detached_style_sheets.get_mut(owner) {
                Some(sheets) => sheets.as_mut_slice(),
                None => &mut [],
            },
        }
    }

    pub fn GetConstructedStyleSheetMut(&mut self, identity: u64) -> Option<&mut CSSStyleSheet> {
        self.constructed_style_sheets.get_mut(&identity)
    }

    /// CSSStyleSheet::DidMutate: a sheet carries rule edits for the next
    /// style update to commit.
    pub fn MarkEditsPending(&mut self) {
        if let Some(pending) = self.pending_edits.first_mut() {
            *pending = true;
        }
    }

    pub fn HasPendingEdits(&self) -> bool {
        self.pending_edits.first().copied().unwrap_or(false)
    }

    /// StyleEngine::UpdateActiveStyle after CSSOM rule edits: every sheet
    /// with live edits is replaced by its committed form (`materialize`),
    /// keeping its identity and advancing its revision, once for all the
    /// edits since the last commit. Whether an active sheet changed.
    pub fn CommitLiveEdits(
        &mut self,
        mut materialize: impl FnMut(&CSSStyleSheet) -> Option<CSSStyleSheet>,
    ) -> bool {
        if !self.pending_edits.first_mut().is_some_and(std::mem::take) {
            return false;
        }
        let mut commit = |sheet: &mut CSSStyleSheet| -> bool {
            if !sheet.HasLiveEdits() {
                return false;
            }
            let Some(mut next) = materialize(sheet) else {
                return false;
            };
            next.PrepareOwnerReplacement(sheet);
            *sheet = next;
            true
        };
        let mut active_changed = false;
        for sheet in &mut self.style_sheets {
            active_changed |= commit(sheet);
        }
        for sheets in self.detached_style_sheets.values_mut() {
            for sheet in sheets {
                commit(sheet);
            }
        }
        let adopted = self
            .adopted_style_sheet_ids
            .values()
            .flatten()
            .copied()
            .collect::<HashSet<_>>();
        for (identity, sheet) in &mut self.constructed_style_sheets {
            if commit(sheet) && adopted.contains(identity) {
                active_changed = true;
            }
        }
        if active_changed {
            self.generation = self
                .generation
                .checked_add(1)
                .expect("CSSOM generation exhausted");
        }
        active_changed
    }

    /// Replace the contents owned by one constructed CSSStyleSheet while
    /// preserving the JavaScript-visible wrapper identity. Constructed sheets
    /// are inactive until adopted, so only an active replacement advances the
    /// collection generation and notifies StyleEngine.
    pub fn ReplaceConstructedStyleSheet(
        &mut self,
        identity: u64,
        mut sheet: CSSStyleSheet,
        receive: impl FnOnce(CSSOMEvent),
    ) -> Result<bool, CSSOMAdoptionError> {
        if sheet.owner_node_id != 0 {
            return Err(CSSOMAdoptionError::StyleSheetHasOwnerNode);
        }
        let Some(existing) = self.constructed_style_sheets.get(&identity) else {
            return Err(CSSOMAdoptionError::UnknownConstructedStyleSheet);
        };
        if existing == &sheet {
            return Ok(false);
        }
        sheet.PrepareOwnerReplacement(existing);
        debug_assert_eq!(sheet.Identity(), identity);
        self.constructed_style_sheets.insert(identity, sheet);
        if self.IsConstructedStyleSheetAdopted(identity) {
            self.generation = self
                .generation
                .checked_add(1)
                .expect("CSSOM generation exhausted");
            receive(CSSOMEvent::StyleSheetChanged);
        }
        Ok(true)
    }

    pub fn SetAdoptedStyleSheets(
        &mut self,
        scope: Owner,
        identities: Vec<u64>,
        receive: impl FnOnce(CSSOMEvent),
    ) -> Result<bool, CSSOMAdoptionError> {
        if identities
            .iter()
            .any(|identity| !self.constructed_style_sheets.contains_key(identity))
        {
            return Err(CSSOMAdoptionError::UnknownConstructedStyleSheet);
        }
        if self.adopted_style_sheet_ids.get(&scope) == Some(&identities) {
            return Ok(false);
        }
        if identities.is_empty() {
            self.adopted_style_sheet_ids.remove(&scope);
        } else {
            self.adopted_style_sheet_ids.insert(scope, identities);
        }
        self.generation = self
            .generation
            .checked_add(1)
            .expect("CSSOM generation exhausted");
        receive(CSSOMEvent::StyleSheetChanged);
        Ok(true)
    }

    pub fn GetAdoptedStyleSheets(&self, scope: &Owner) -> Vec<&CSSStyleSheet> {
        let Some(ids) = self.adopted_style_sheet_ids.get(scope) else {
            return Vec::new();
        };
        let mut sheets = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(sheet) = self.constructed_style_sheets.get(id) {
                sheets.push(sheet);
            }
        }
        sheets
    }

    pub fn IsStyleSheetAdoptedBy(&self, identity: u64, scope: &Owner) -> bool {
        self.adopted_style_sheet_ids
            .get(scope)
            .is_some_and(|identities| identities.contains(&identity))
    }

    pub fn IsConstructedStyleSheetAdopted(&self, identity: u64) -> bool {
        self.adopted_style_sheet_ids
            .values()
            .any(|identities| identities.contains(&identity))
    }

    /// Preserve AppendStyleSheet's owner-node replacement and same-value no-op.
    /// Ownerless sheets retain source order and are always appended.
    pub fn ApplyMutation(
        &mut self,
        mutation: CSSOMMutation<Owner>,
        receive: impl FnOnce(CSSOMEvent),
    ) -> bool {
        let CSSOMMutation::AddStyleSheet {
            mut sheet,
            detached_owner,
        } = mutation;
        if detached_owner.is_none() && sheet.owner_node_id != 0 {
            self.style_sheet_owners.insert(sheet.owner_node_id);
        }
        let sheets = if let Some(owner) = detached_owner {
            self.detached_style_sheets.entry(owner).or_default()
        } else {
            &mut self.style_sheets
        };
        if sheet.owner_node_id != 0 {
            if let Some(existing) = sheets
                .iter_mut()
                .find(|existing| existing.owner_node_id == sheet.owner_node_id)
            {
                if *existing == sheet {
                    return false;
                }
                sheet.PrepareOwnerReplacement(existing);
                *existing = sheet;
            } else {
                sheets.push(sheet);
            }
        } else {
            sheets.push(sheet);
        }
        self.generation = self
            .generation
            .checked_add(1)
            .expect("CSSOM generation exhausted");
        receive(CSSOMEvent::StyleSheetChanged);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn removing_an_owner_releases_contents_without_retargeting_wrappers() {
        let mut catalog = CSSOM::<u64>::default();
        let add = |catalog: &mut CSSOM<u64>, owner, source| {
            let mut sheet = crate::ParseCSS(source);
            sheet.owner_node_id = owner;
            sheet.AttachParsedBacking(source, Rc::new(()));
            let cached = sheet.CacheContents();
            catalog.ApplyMutation(
                CSSOMMutation::AddStyleSheet { sheet, detached_owner: None },
                |_| {},
            );
            cached
        };
        let first = add(&mut catalog, 1, ".first { color: red }");
        let second = add(&mut catalog, 2, ".second { color: blue }");
        let key = catalog.WrapStyleSheet(1);
        catalog.ClearOwnerNode(1);
        assert!(first.Restore().is_none());
        assert_eq!(catalog.WrapStyleSheet(0), key);
        let old = catalog.WrappedStyleSheet(key).unwrap();
        let mut copy = second.Restore().unwrap();
        assert!(std::ptr::eq(&old.rules[0], &copy.rules[0]));
        copy.rules.clear();
        assert_eq!(old.rules.len(), 1);
        catalog.ClearOwnerNode(2);
        assert!(catalog.GetStyleSheets(None).is_empty());
        add(&mut catalog, 2, ".new { color: black }");
        assert_ne!(catalog.WrapStyleSheet(0), key);
        let detached = catalog.WrappedStyleSheet(key).unwrap();
        assert_eq!(detached.owner_node_id, 0);
        assert_eq!(detached.rules[0].selector_text, ".second");
    }

    #[test]
    fn replacement_noop_and_owner_scopes_preserve_source_order() {
        let mut catalog = CSSOM::<u64>::default();
        let mut sheet = crate::ParseCSS("div { color: red }");
        sheet.owner_node_id = 7;
        let mut notifications = 0;
        let mut apply = |catalog: &mut CSSOM<u64>, sheet, detached_owner| {
            catalog.ApplyMutation(
                CSSOMMutation::AddStyleSheet {
                    sheet,
                    detached_owner,
                },
                |_| notifications += 1,
            )
        };
        assert!(apply(&mut catalog, sheet.clone(), None));
        assert!(!apply(&mut catalog, sheet.clone(), None));
        let mut replacement = crate::ParseCSS("div { color: blue }");
        replacement.owner_node_id = 7;
        assert!(apply(&mut catalog, replacement.clone(), None));
        assert!(apply(&mut catalog, sheet.clone(), Some(42)));
        let ownerless = crate::ParseCSS("span { color: green }");
        assert!(apply(&mut catalog, ownerless.clone(), None));
        assert!(apply(&mut catalog, ownerless.clone(), None));
        assert_eq!(
            catalog.GetStyleSheets(None),
            &[replacement, ownerless.clone(), ownerless]
        );
        assert_eq!(catalog.GetStyleSheets(Some(&42)), &[sheet]);
        assert!(catalog.GetStyleSheets(Some(&43)).is_empty());
        assert!(catalog.HasStyleSheetForOwner(7));
        assert!(!catalog.HasStyleSheetForOwner(0));
        assert!(!catalog.HasStyleSheetForOwner(42));
        assert_eq!(catalog.Generation(), 5);
        assert_eq!(notifications, 5);
    }

    #[test]
    fn owner_replacement_preserves_identity_and_advances_revision() {
        let mut catalog = CSSOM::<u64>::default();
        let mut first = crate::ParseCSS("div { color: red }");
        first.owner_node_id = 7;
        first.AttachParsedBacking("div { color: red }", Rc::new(11_u32));
        let identity = first.Identity();
        assert!(catalog.ApplyMutation(
            CSSOMMutation::AddStyleSheet {
                sheet: first.clone(),
                detached_owner: None,
            },
            |_| {},
        ));
        assert!(!catalog.ApplyMutation(
            CSSOMMutation::AddStyleSheet {
                sheet: first,
                detached_owner: None,
            },
            |_| {},
        ));

        let mut replacement = crate::ParseCSS("div { color: blue }");
        replacement.owner_node_id = 7;
        replacement.AttachParsedBacking("div { color: blue }", Rc::new(22_u32));
        assert!(catalog.ApplyMutation(
            CSSOMMutation::AddStyleSheet {
                sheet: replacement,
                detached_owner: None,
            },
            |_| {},
        ));
        let retained = &catalog.GetStyleSheets(None)[0];
        assert_eq!((retained.Identity(), retained.Revision()), (identity, 2));
        assert_eq!(retained.SourceText(), "div { color: blue }");
        assert!(retained.HasCurrentSource());
        assert_eq!(*retained.ParsedBacking::<u32>().unwrap(), 22);
        assert!(!format!("{retained:?}").contains("parsed_backing"));

        let mut projected_edit = retained.clone();
        projected_edit.rules[0].declaration_text = " color: green ".into();
        assert!(catalog.ApplyMutation(
            CSSOMMutation::AddStyleSheet {
                sheet: projected_edit,
                detached_owner: None,
            },
            |_| {},
        ));
        let retained = &catalog.GetStyleSheets(None)[0];
        assert_eq!((retained.Identity(), retained.Revision()), (identity, 3));
        assert!(!retained.HasCurrentSource());
        assert!(retained.ParsedBacking::<u32>().is_none());
    }

    #[test]
    fn constructed_sheet_adoption_retains_order_multiplicity_and_scope_identity() {
        let mut catalog = CSSOM::<u64>::default();
        let mut first = crate::ParseCSS("@scope { .first { color: red } }");
        first.AttachParsedBacking("@scope { .first { color: red } }", Rc::new(()));
        let mut second = crate::ParseCSS(".second { color: blue }");
        second.AttachParsedBacking(".second { color: blue }", Rc::new(()));
        let first_id = first.Identity();
        let second_id = second.Identity();
        assert_ne!(first_id, 0);
        assert_ne!(second_id, 0);
        assert!(catalog.RegisterConstructedStyleSheet(first).unwrap());
        assert!(catalog.RegisterConstructedStyleSheet(second).unwrap());
        assert!(catalog.GetStyleSheets(None).is_empty());

        let mut notifications = 0;
        assert!(catalog
            .SetAdoptedStyleSheets(10, vec![first_id, second_id, first_id], |_| {
                notifications += 1
            })
            .unwrap());
        assert!(catalog
            .SetAdoptedStyleSheets(20, vec![first_id], |_| notifications += 1)
            .unwrap());
        assert!(!catalog
            .SetAdoptedStyleSheets(20, vec![first_id], |_| notifications += 1)
            .unwrap());
        assert_eq!(notifications, 2);
        assert_eq!(
            catalog
                .GetAdoptedStyleSheets(&10)
                .iter()
                .map(|sheet| sheet.Identity())
                .collect::<Vec<_>>(),
            [first_id, second_id, first_id]
        );
        assert!(catalog.HasAdoptedStyleSheets(&10));
        assert!(catalog.HasAdoptedStyleSheets(&20));
        assert!(!catalog.HasAdoptedStyleSheets(&30));
        assert!(catalog.IsStyleSheetAdoptedBy(first_id, &10));
        assert!(catalog.IsStyleSheetAdoptedBy(first_id, &20));
        assert!(!catalog.IsStyleSheetAdoptedBy(second_id, &20));
        assert_eq!(catalog.Generation(), 2);

        assert_eq!(
            catalog.SetAdoptedStyleSheets(30, vec![u64::MAX], |_| {}),
            Err(CSSOMAdoptionError::UnknownConstructedStyleSheet)
        );
        let mut owned = crate::ParseCSS("div{}");
        owned.owner_node_id = 7;
        assert_eq!(
            catalog.RegisterConstructedStyleSheet(owned),
            Err(CSSOMAdoptionError::StyleSheetHasOwnerNode)
        );
    }
}
