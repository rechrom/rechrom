//! HTML table collections. The row retains cells for focus navigation and script.
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Source: html/html_table_row_element.cc:135-137;
//! html/html_collection.cc:75-80,226-228,295-320.
#![allow(non_snake_case)]
use super::{DOMNodeClass, PersistentDocument};
use std::{cell::RefCell, rc::Rc};
#[derive(Clone, Debug, Default)]
pub(super) struct HTMLTableRowElement {
    cells: RefCell<Option<Rc<Vec<usize>>>>,
}
impl PersistentDocument {
    // kTRCells has no attribute invalidation. Structural mutations invalidate
    // only this row's canonical collection, never an unrelated table/row.
    pub(super) fn InvalidateTableRowCells(&self, row: usize) {
        if let DOMNodeClass::HTMLTableRowElement(owner) = &self.arena[row].class {
            *owner.cells.borrow_mut() = None;
        }
    }
    pub fn IsHTMLTableRowElementForFocusgroup(&self, node: usize) -> bool {
        matches!(self.arena[node].class, DOMNodeClass::HTMLTableRowElement(_))
    }
    pub fn TableRowCellAtIndex(&self, row: usize, index: u32) -> Option<usize> {
        self.TableRowCells(row).get(index as usize).copied()
    }
    pub fn TableRowCells(&self, row: usize) -> Rc<Vec<usize>> {
        let DOMNodeClass::HTMLTableRowElement(owner) = &self.arena[row].class else {
            return Rc::default();
        };
        if let Some(cells) = owner.cells.borrow().as_ref() {
            return Rc::clone(cells);
        }
        let cells: Rc<Vec<_>> = Rc::new(
            self.arena[row]
                .children
                .iter()
                .copied()
                .filter(|&child| {
                    matches!(self.arena[child].class, DOMNodeClass::HTMLTableCellElement)
                })
                .collect(),
        );
        *owner.cells.borrow_mut() = Some(Rc::clone(&cells));
        cells
    }

    // HTMLCollection::ElementMatches (html_collection.cc:224-231).
    // kTableTBodies and kTSectionRows only visit direct children.
    pub fn TableBodies(&self, table: usize) -> impl DoubleEndedIterator<Item = usize> + '_ {
        self.arena[table]
            .Children()
            .iter()
            .copied()
            .filter(|&child| self.arena[child].IsHTMLElement("tbody"))
    }

    pub fn TableSectionRows(&self, section: usize) -> impl DoubleEndedIterator<Item = usize> + '_ {
        self.arena[section]
            .Children()
            .iter()
            .copied()
            .filter(|&child| self.arena[child].IsHTMLElement("tr"))
    }

    // HTMLTableRowsCollection::RowAfter / LastRow (html_table_rows_collection.cc:46-136).
    // All heads, direct rows interleaved with bodies, then all feet. Reversing
    // the same traversal finds the last row without materializing the list.
    pub fn TableRows(&self, table: usize) -> impl DoubleEndedIterator<Item = usize> + '_ {
        let children = self.arena[table].Children();
        let group = move |tag: &'static str| {
            children.iter().flat_map(move |child| {
                let node = &self.arena[*child];
                let candidates = if node.IsHTMLElement(tag) {
                    node.Children()
                } else if tag == "tbody" {
                    std::slice::from_ref(child)
                } else {
                    &[]
                };
                candidates
                    .iter()
                    .copied()
                    .filter(move |&i| self.arena[i].IsHTMLElement("tr"))
            })
        };
        group("thead").chain(group("tbody")).chain(group("tfoot"))
    }
}
