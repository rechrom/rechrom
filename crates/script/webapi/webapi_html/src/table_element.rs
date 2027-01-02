//! Live HTML table collections and their mutators (Blink core/html at
//! 6c1d401f). Membership belongs to Document. The generated HTML bindings
//! validate the index against that same traversal before any DOM mutation.

use std::cell::RefCell;

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::DOM;
use javascript::javascript_runtime::HostObjectRef;
use webapi_bindings::idl::{IDLException, IDLResult};

use crate::bindings::{HTMLElementBinding, Pending};
use crate::idl::{HTMLTableElementImpl, HTMLTableRowElementImpl, HTMLTableSectionElementImpl};

enum Insert {
    Body,
    Row,
    Cell,
    RowWithBody,
}

/// A validated insertion. Release the document borrow before emitting any
/// mutation and ask the owner for each new id at the point of allocation.
pub struct TableInsertion {
    document: u64,
    parent: u64,
    before: Option<u64>,
    kind: Insert,
}

impl TableInsertion {
    pub fn Run(self, owner: &RefCell<DOM>, emit: &mut dyn FnMut(&DOMMutation)) -> HostObjectRef {
        let mut create = |name: &str| {
            let id = owner.borrow().GetDocument().NextNodeId();
            emit(&DOMMutation {
                mutation_type: DOMMutationType::kCreateElement,
                target_node_id: self.document,
                child_node_id: id,
                name: name.into(),
                ..Default::default()
            });
            id
        };
        let element = create(match self.kind {
            Insert::Body | Insert::RowWithBody => "tbody",
            Insert::Row => "tr",
            Insert::Cell => "td",
        });
        // HTMLTableElement::insertRow, html_table_element.cc:213-227.
        // Attach the row to the detached body before exposing the body.
        let result = if matches!(self.kind, Insert::RowWithBody) {
            let row = create("tr");
            emit(&DOMMutation {
                mutation_type: DOMMutationType::kAppendChild,
                target_node_id: element,
                child_node_id: row,
                ..Default::default()
            });
            row
        } else {
            element
        };
        emit(&DOMMutation {
            mutation_type: if self.before.is_some() {
                DOMMutationType::kInsertBefore
            } else {
                DOMMutationType::kAppendChild
            },
            target_node_id: self.parent,
            child_node_id: element,
            before_node_id: self.before.unwrap_or_default(),
            ..Default::default()
        });
        HostObjectRef { id: result }
    }
}

impl HTMLElementBinding<'_> {
    fn InsertTableElement(
        &self,
        kind: Insert,
        parent: usize,
        before: Option<usize>,
    ) -> IDLResult<HostObjectRef> {
        self.Defer(Pending::InsertTableElement(TableInsertion {
            document: self.document.NodeDocumentHandle(self.index).Id(),
            parent: self.document.Node(parent).Id(),
            before: before.map(|i| self.document.Node(i).Id()),
            kind,
        }))
    }

    fn DeleteTableRow(
        &self,
        mut rows: impl DoubleEndedIterator<Item = usize>,
        index: i32,
        error: fn(i32, usize) -> IDLException,
    ) -> IDLResult<()> {
        if index == -1 {
            return rows
                .next_back()
                .map_or(Ok(()), |row| self.RemoveTableChild(row));
        }
        let (_, row) = RowPosition(rows, index, error)?;
        self.RemoveTableChild(row.ok_or_else(|| error(index, index as usize))?)
    }

    fn RemoveTableChild(&self, child: usize) -> IDLResult<()> {
        let node = self.document.Node(child);
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kRemoveChild,
            target_node_id: self
                .document
                .Node(node.Parent().expect("table collection member"))
                .Id(),
            child_node_id: node.Id(),
            ..Default::default()
        })
    }
}

// HTMLTableElement::insertRow visits rows up to index. At the end,
// the last row still determines the section to which we must append.
fn RowPosition(
    mut rows: impl DoubleEndedIterator<Item = usize>,
    index: i32,
    error: fn(i32, usize) -> IDLException,
) -> IDLResult<(Option<usize>, Option<usize>)> {
    if index < -1 {
        return Err(error(index, rows.count()));
    }
    if index == -1 {
        return Ok((rows.next_back(), None));
    }
    let mut last = None;
    for i in 0..index {
        last = Some(rows.next().ok_or_else(|| error(index, i as usize))?);
    }
    Ok((last, rows.next()))
}

fn TableIndexError(index: i32, count: usize) -> IDLException {
    let message = if index < -1 {
        format!("The index provided ({index}) is less than -1.")
    } else {
        format!("The index provided ({index}) is greater than the number of rows in the table ({count}).")
    };
    IDLException::DOM("IndexSizeError", message)
}

// html_table_element.cc:157-164, 178-267, 657-663.
impl HTMLTableElementImpl for HTMLElementBinding<'_> {
    fn tBodies(&self) -> IDLResult<HostObjectRef> {
        self.Defer(Pending::LiveCollection("tableBodies"))
    }

    fn createTBody(&mut self) -> IDLResult<HostObjectRef> {
        let before = self
            .document
            .TableBodies(self.index)
            .next_back()
            .and_then(|body| self.document.Node(body).NextSibling());
        self.InsertTableElement(Insert::Body, self.index, before)
    }

    fn rows(&self) -> IDLResult<HostObjectRef> {
        self.Defer(Pending::LiveCollection("tableRows"))
    }

    fn insertRow(&mut self, index: i32) -> IDLResult<HostObjectRef> {
        let (last, before) =
            RowPosition(self.document.TableRows(self.index), index, TableIndexError)?;
        let parent = before
            .or(last)
            .and_then(|row| self.document.Node(row).Parent())
            .or_else(|| self.document.TableBodies(self.index).next_back());
        match parent {
            Some(parent) => self.InsertTableElement(Insert::Row, parent, before),
            None => self.InsertTableElement(Insert::RowWithBody, self.index, None),
        }
    }

    fn deleteRow(&mut self, index: i32) -> IDLResult<()> {
        self.DeleteTableRow(self.document.TableRows(self.index), index, TableIndexError)
    }
}

fn SectionIndexError(index: i32, count: usize) -> IDLException {
    IDLException::DOM(
        "IndexSizeError",
        format!("The provided index ({index} is outside the range [-1, {count}]."),
    )
}

// html_table_section_element.cc:50-100. Section collections do not descend
// into other tables, and a disconnected section can own rows.
impl HTMLTableSectionElementImpl for HTMLElementBinding<'_> {
    fn rows(&self) -> IDLResult<HostObjectRef> {
        self.Defer(Pending::LiveCollection("sectionRows"))
    }

    fn insertRow(&mut self, index: i32) -> IDLResult<HostObjectRef> {
        let before = if index == -1 {
            None
        } else {
            RowPosition(
                self.document.TableSectionRows(self.index),
                index,
                SectionIndexError,
            )?
            .1
        };
        self.InsertTableElement(Insert::Row, self.index, before)
    }

    fn deleteRow(&mut self, index: i32) -> IDLResult<()> {
        self.DeleteTableRow(
            self.document.TableSectionRows(self.index),
            index,
            SectionIndexError,
        )
    }
}

// html_table_row_element.cc:51-137.
impl HTMLElementBinding<'_> {
    fn RowIndex(&self, section_only: bool) -> i32 {
        let Some(mut parent) = self.Node().Parent() else {
            return -1;
        };
        let node = self.document.Node(parent);
        if node.IsHTMLElement("thead") || node.IsHTMLElement("tbody") || node.IsHTMLElement("tfoot")
        {
            if section_only {
                return self
                    .document
                    .TableSectionRows(parent)
                    .position(|i| i == self.index)
                    .map_or(-1, |i| i as i32);
            }
            let Some(table) = node.Parent() else {
                return -1;
            };
            parent = table;
        }
        if !self.document.Node(parent).IsHTMLElement("table") {
            return -1;
        }
        self.document
            .TableRows(parent)
            .position(|i| i == self.index)
            .map_or(-1, |i| i as i32)
    }
}

impl HTMLTableRowElementImpl for HTMLElementBinding<'_> {
    fn rowIndex(&self) -> IDLResult<i32> {
        Ok(self.RowIndex(false))
    }

    fn sectionRowIndex(&self) -> IDLResult<i32> {
        Ok(self.RowIndex(true))
    }

    fn cells(&self) -> IDLResult<HostObjectRef> {
        self.Defer(Pending::LiveCollection("rowCells"))
    }

    fn insertCell(&mut self, index: i32) -> IDLResult<HostObjectRef> {
        let cells = self.document.TableRowCells(self.index);
        if index < -1 || index > cells.len() as i32 {
            return Err(IDLException::DOM(
                "IndexSizeError",
                format!(
                    "The value provided ({index}) is outside the range [-1, {}].",
                    cells.len()
                ),
            ));
        }
        let before = if index == -1 {
            None
        } else {
            cells.get(index as usize).copied()
        };
        self.InsertTableElement(Insert::Cell, self.index, before)
    }

    fn deleteCell(&mut self, index: i32) -> IDLResult<()> {
        let cells = self.document.TableRowCells(self.index);
        if index < -1 || index >= cells.len() as i32 {
            return Err(IDLException::DOM(
                "IndexSizeError",
                format!(
                    "The value provided ({index}) is outside the range [0, {}).",
                    cells.len()
                ),
            ));
        }
        if index == -1 {
            return cells
                .last()
                .map_or(Ok(()), |&cell| self.RemoveTableChild(cell));
        }
        self.RemoveTableChild(cells[index as usize])
    }
}
