//! Blink html/forms/html_form_controls_collection.cc:61-197,
//! html_form_element.cc:1540-1599,1633-1680 and radio_node_list.cc:88-132.
//! The collection and past names belong to the form in the DOM arena.
//! A listed element (notably an image input) need not be enumerable.
use super::{DOMInputType, PersistentDocument};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub enum DOMFormNamedItem {
    Element(u64),
    RadioNodeList { only_images: bool },
}

#[derive(Default)]
struct NamedItems {
    first_id: Option<u64>,
    first_name: Option<u64>,
    count: usize,
    images: bool,
}

#[derive(Default)]
pub(super) struct FormControlsCollection {
    controls: Rc<Vec<u64>>,
    images: Vec<u64>,
    names: HashMap<String, NamedItems>,
}

impl FormControlsCollection {
    // HTMLCollection::NamedItems appends the id results before the name
    // results. RadioNodeList itself uses tree order for both.
    fn add(&mut self, document: &PersistentDocument, index: usize, image: bool) {
        let node = document.Node(index);
        let id = node.FindAttribute("id").map_or("", |a| a.value.as_str());
        let name = node.FindAttribute("name").map_or("", |a| a.value.as_str());
        for (key, by_id) in [(id, true), (name, false)] {
            if key.is_empty() || (!by_id && key == id) {
                continue;
            }
            let items = self.names.entry(key.to_owned()).or_default();
            if image && items.count != 0 && !items.images {
                continue;
            }
            items.images = image;
            items.count += 1;
            if by_id {
                items.first_id.get_or_insert(node.Id());
            } else {
                items.first_name.get_or_insert(node.Id());
            }
        }
    }

    fn collect_images(&mut self, document: &PersistentDocument, root: usize) {
        for &index in document.Node(root).Children() {
            let node = document.Node(index);
            if node.IsHTMLElement("form") {
                continue;
            }
            if node.IsHTMLElement("img") {
                self.images.push(node.Id());
                self.add(document, index, true);
            }
            self.collect_images(document, index);
        }
    }
}

impl PersistentDocument {
    fn FormControlsCollection(&self, form: usize) -> Rc<FormControlsCollection> {
        let key = self.Node(form).Id();
        let revision = self.tree_versions.collection_membership_revision;
        if revision != u64::MAX {
            if let Some((version, items)) = self.form_collection_state.borrow().controls.get(&key) {
                if *version == revision {
                    return items.clone();
                }
            }
        }
        let listed = self.ListedFormControlNodeIds(form);
        let mut result = FormControlsCollection::default();
        let mut filtered = None;
        for (pos, &id) in listed.iter().enumerate() {
            let Some(index) = self.FindNodeById(id) else {
                continue;
            };
            if self.InputType(index) == Some(DOMInputType::kImage) {
                filtered.get_or_insert_with(|| listed[..pos].to_vec());
                continue;
            }
            if let Some(ids) = &mut filtered {
                ids.push(id);
            }
            result.add(self, index, false);
        }
        result.controls = filtered.map_or(listed, Rc::new);
        result.collect_images(self, form);
        let result = Rc::new(result);
        if revision != u64::MAX {
            self.form_collection_state
                .borrow_mut()
                .controls
                .insert(key, (revision, result.clone()));
        }
        result
    }

    pub fn EnumerableFormControlNodeIds(&self, form: usize) -> Rc<Vec<u64>> {
        self.FormControlsCollection(form).controls.clone()
    }

    /// HTMLFormElement::GetNamedElements and HTMLFormControlsCollection::
    /// namedGetter share the id/name cache, but only the form consults and
    /// records past names or returns an individual image.
    pub fn FormNamedItem(
        &self,
        form: usize,
        name: &str,
        on_form: bool,
    ) -> Option<DOMFormNamedItem> {
        if name.is_empty() {
            return None;
        }
        let collection = self.FormControlsCollection(form);
        let key = self.Node(form).Id();
        let Some(items) = collection.names.get(name) else {
            if !on_form {
                return None;
            }
            let state = self.form_collection_state.borrow();
            let &id = state.past_names.get(&key)?.get(name)?;
            return Some(DOMFormNamedItem::Element(id));
        };
        let first = items.first_id.or(items.first_name)?;
        if on_form {
            let mut state = self.form_collection_state.borrow_mut();
            let past = state.past_names.entry(key).or_default();
            if past.get(name) != Some(&first) {
                past.insert(name.to_owned(), first);
            }
        }
        if items.count > 1 {
            return Some(DOMFormNamedItem::RadioNodeList {
                only_images: on_form && items.images,
            });
        }
        (on_form || !items.images).then_some(DOMFormNamedItem::Element(first))
    }

    pub fn RadioNodeListMembers(&self, form: usize, name: &str, only_images: bool) -> Vec<u64> {
        let collection = self.FormControlsCollection(form);
        let nodes = if only_images {
            &collection.images
        } else {
            collection.controls.as_ref()
        };
        nodes
            .iter()
            .copied()
            .filter(|&id| {
                let Some(index) = self.FindNodeById(id) else {
                    return false;
                };
                let node = self.Node(index);
                ["id", "name"]
                    .iter()
                    .any(|attr| node.FindAttribute(attr).is_some_and(|a| a.value == name))
            })
            .collect()
    }

    // HTMLFormElement::Disassociate/RemoveFromPastNamesMap. Association
    // here is computed by the arena rather than a retained ListedElement.
    // Drop obsolete entries at the mutation, even for remove + reinsert
    // with no intervening script read. A rename alone keeps the entry.
    pub(super) fn PrunePastFormNames(&self) {
        let mut state = self.form_collection_state.borrow_mut();
        state.past_names.retain(|&form_id, past| {
            let Some(form) = self.FindNodeById(form_id) else {
                return false;
            };
            past.retain(|_, &mut id| {
                let Some(index) = self.FindNodeById(id) else {
                    return false;
                };
                if self.Node(index).IsHTMLElement("img") {
                    let mut parent = self.Node(index).Parent();
                    while let Some(ancestor) = parent {
                        if self.Node(ancestor).IsHTMLElement("form") {
                            return ancestor == form;
                        }
                        parent = self.Node(ancestor).Parent();
                    }
                    return false;
                }
                self.FormOwner(index) == Some(form)
            });
            !past.is_empty()
        });
    }
}
