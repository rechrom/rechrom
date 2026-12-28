//! The native implementation of the generated Range, NodeRange and
//! AbstractRange interfaces (idl/range.idl, node_range.idl,
//! abstract_range.idl) over the DOM-owned live range (Blink core/dom
//! range.cc). The facade resolves the Range wrapper (interaction's
//! ScriptNativeObject) to its `dom::DOMRangeHandle`; boundary changes and
//! content operations act on the live range and the document directly, as
//! the Range operations of `range` did.

use std::cmp::Ordering;

use dom::persistent_document::DOMNodeType;
use dom::{DOMBoundaryPoint, DOMRangeError, DOMRangeHandle, Document};
use javascript::javascript_runtime::HostObjectRef;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::idl::*;

pub struct RangeBinding<'a> {
    pub(crate) document: &'a mut Document,
    pub(crate) range: &'a DOMRangeHandle,
    /// Resolves another Range wrapper to its live range
    /// (compareBoundaryPoints' sourceRange).
    pub(crate) ranges: &'a dyn Fn(u64) -> Option<DOMRangeHandle>,
}

/// The DOMException of a range algorithm error (Range::CheckNodeWOffset and
/// friends).
pub fn Exception(error: DOMRangeError) -> IDLException {
    let error = dom::error::DOMException::from(error);
    let name = match error.kind {
        dom::error::DOMExceptionKind::InvalidArgument => match error.message {
            "range offset exceeds node length" => "IndexSizeError",
            "invalid range boundary node type" => "InvalidNodeTypeError",
            "range insertion would violate the node hierarchy" => "HierarchyRequestError",
            "range belongs to another document" => "WrongDocumentError",
            _ => "NotFoundError",
        },
        kind => crate::dom_exception::DOMExceptionName(kind).unwrap_or("InvalidStateError"),
    };
    IDLException::DOM(name, error.message)
}

impl RangeBinding<'_> {
    fn Snapshot(&self) -> IDLResult<dom::DOMStaticRange> {
        self.document
            .Range(self.range)
            .ok_or_else(|| Exception(DOMRangeError::WrongDocument))
    }

    fn Node(&self, node: HostObjectRef) -> IDLResult<usize> {
        self.document
            .FindNodeById(node.id)
            .ok_or_else(|| Exception(DOMRangeError::MissingNode))
    }

    /// (parent, index) of `node`, for the setStartBefore family.
    fn Position(&self, node: HostObjectRef) -> IDLResult<(u64, usize)> {
        let index = self.Node(node)?;
        let parent = self
            .document
            .Node(index)
            .Parent()
            .ok_or_else(|| Exception(DOMRangeError::InvalidNodeType))?;
        let position = self
            .document
            .Node(parent)
            .Children()
            .iter()
            .position(|&child| child == index)
            .expect("a child of its parent");
        Ok((self.document.Node(parent).Id(), position))
    }

    fn SetStartPoint(&mut self, node_id: u64, offset: usize) -> IDLResult<()> {
        self.document
            .SetRangeStart(self.range, DOMBoundaryPoint { node_id, offset })
            .map_err(Exception)
    }

    fn SetEndPoint(&mut self, node_id: u64, offset: usize) -> IDLResult<()> {
        self.document
            .SetRangeEnd(self.range, DOMBoundaryPoint { node_id, offset })
            .map_err(Exception)
    }

    /// range.cc Range::comparePoint's validity checks and ordering.
    fn ComparePointOrdering(&self, node: HostObjectRef, offset: u32) -> IDLResult<Option<Ordering>> {
        let snapshot = self.Snapshot()?;
        let point = DOMBoundaryPoint {
            node_id: node.id,
            offset: offset as usize,
        };
        self.document
            .ValidateRangeBoundaryPoints(point, point)
            .map_err(Exception)?;
        let Ok(before_start) = self.document.CompareBoundaryPoints(point, snapshot.start) else {
            // Another root: WrongDocumentError for comparePoint, false for
            // isPointInRange.
            return Ok(None);
        };
        if before_start == Ordering::Less {
            return Ok(Some(Ordering::Less));
        }
        let after_end = self
            .document
            .CompareBoundaryPoints(point, snapshot.end)
            .map_err(Exception)?;
        Ok(Some(if after_end == Ordering::Greater {
            Ordering::Greater
        } else {
            Ordering::Equal
        }))
    }
}

impl AbstractRangeImpl for RangeBinding<'_> {
    fn startOffset(&self) -> IDLResult<u32> {
        Ok(self.Snapshot()?.start.offset as u32)
    }

    fn endOffset(&self) -> IDLResult<u32> {
        Ok(self.Snapshot()?.end.offset as u32)
    }

    fn collapsed(&self) -> IDLResult<bool> {
        Ok(self.Snapshot()?.Collapsed())
    }
}

impl NodeRangeImpl for RangeBinding<'_> {
    fn startContainer(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.Snapshot()?.start.node_id,
        })
    }

    fn endContainer(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.Snapshot()?.end.node_id,
        })
    }
}

impl RangeImpl for RangeBinding<'_> {
    // range.cc:194-204 Range::commonAncestorContainer.
    fn commonAncestorContainer(&self) -> IDLResult<HostObjectRef> {
        self.document
            .RangeCommonAncestorContainer(self.range)
            .map(|id| HostObjectRef { id })
            .ok_or_else(|| Exception(DOMRangeError::WrongDocument))
    }

    fn setStart(&mut self, node: HostObjectRef, offset: u32) -> IDLResult<()> {
        self.SetStartPoint(node.id, offset as usize)
    }

    fn setEnd(&mut self, node: HostObjectRef, offset: u32) -> IDLResult<()> {
        self.SetEndPoint(node.id, offset as usize)
    }

    fn setStartBefore(&mut self, node: HostObjectRef) -> IDLResult<()> {
        let (parent, index) = self.Position(node)?;
        self.SetStartPoint(parent, index)
    }

    fn setStartAfter(&mut self, node: HostObjectRef) -> IDLResult<()> {
        let (parent, index) = self.Position(node)?;
        self.SetStartPoint(parent, index + 1)
    }

    fn setEndBefore(&mut self, node: HostObjectRef) -> IDLResult<()> {
        let (parent, index) = self.Position(node)?;
        self.SetEndPoint(parent, index)
    }

    fn setEndAfter(&mut self, node: HostObjectRef) -> IDLResult<()> {
        let (parent, index) = self.Position(node)?;
        self.SetEndPoint(parent, index + 1)
    }

    fn collapse(&mut self, to_start: bool) -> IDLResult<()> {
        let snapshot = self.Snapshot()?;
        let point = if to_start { snapshot.start } else { snapshot.end };
        self.document
            .SetRange(self.range, point, point)
            .map_err(Exception)
    }

    fn selectNode(&mut self, node: HostObjectRef) -> IDLResult<()> {
        let (parent, index) = self.Position(node)?;
        self.document
            .SetRange(
                self.range,
                DOMBoundaryPoint { node_id: parent, offset: index },
                DOMBoundaryPoint { node_id: parent, offset: index + 1 },
            )
            .map_err(Exception)
    }

    fn selectNodeContents(&mut self, node: HostObjectRef) -> IDLResult<()> {
        let index = self.Node(node)?;
        if self.document.Node(index).Type() == DOMNodeType::kDocumentType {
            return Err(Exception(DOMRangeError::InvalidNodeType));
        }
        let end = crate::range::NodeContentsEnd(self.document, index);
        self.document
            .SetRange(self.range, DOMBoundaryPoint { node_id: node.id, offset: 0 }, end)
            .map_err(Exception)
    }

    // range.cc Range::compareBoundaryPoints.
    fn compareBoundaryPoints(&mut self, how: u16, source: HostObjectRef) -> IDLResult<i16> {
        let source = (self.ranges)(source.id)
            .ok_or_else(|| IDLException::TypeError("parameter 2 is not of type 'Range'.".into()))?;
        let this = self.Snapshot()?;
        let other = self
            .document
            .Range(&source)
            .ok_or_else(|| Exception(DOMRangeError::WrongDocument))?;
        let (a, b) = match how {
            0 => (this.start, other.start),
            1 => (this.end, other.start),
            2 => (this.end, other.end),
            3 => (this.start, other.end),
            _ => {
                return Err(IDLException::DOM(
                    "NotSupportedError",
                    format!("The comparison method provided must be one of 'START_TO_START', 'START_TO_END', 'END_TO_END', or 'END_TO_START'."),
                ))
            }
        };
        let order = self.document.CompareBoundaryPoints(a, b).map_err(|_| {
            IDLException::DOM("WrongDocumentError", "The two Ranges are not in the same tree.")
        })?;
        Ok(match order {
            Ordering::Less => -1,
            Ordering::Equal => 0,
            Ordering::Greater => 1,
        })
    }

    fn deleteContents(&mut self) -> IDLResult<()> {
        self.document.DeleteRangeContents(self.range).map_err(Exception)
    }

    // range.cc Range::extractContents (ProcessContents, kExtractContents).
    fn extractContents(&mut self) -> IDLResult<HostObjectRef> {
        let fragment = self
            .document
            .ExtractRangeContents(self.range)
            .map_err(Exception)?;
        Ok(HostObjectRef {
            id: self.document.Node(fragment).Id(),
        })
    }

    // range.cc Range::cloneContents (ProcessContents, kCloneContents).
    fn cloneContents(&mut self) -> IDLResult<HostObjectRef> {
        let fragment = self
            .document
            .CloneRangeContents(self.range)
            .map_err(Exception)?;
        Ok(HostObjectRef {
            id: self.document.Node(fragment).Id(),
        })
    }

    fn insertNode(&mut self, node: HostObjectRef) -> IDLResult<()> {
        self.document
            .InsertRangeNode(self.range, node.id)
            .map_err(Exception)
    }

    // range.cc Range::detach does nothing.
    fn detach(&mut self) -> IDLResult<()> {
        Ok(())
    }

    fn isPointInRange(&mut self, node: HostObjectRef, offset: u32) -> IDLResult<bool> {
        Ok(self.ComparePointOrdering(node, offset)? == Some(Ordering::Equal))
    }

    fn comparePoint(&mut self, node: HostObjectRef, offset: u32) -> IDLResult<i16> {
        match self.ComparePointOrdering(node, offset)? {
            Some(Ordering::Less) => Ok(-1),
            Some(Ordering::Equal) => Ok(0),
            Some(Ordering::Greater) => Ok(1),
            None => Err(IDLException::DOM(
                "WrongDocumentError",
                "The node provided and the Range are not in the same tree.",
            )),
        }
    }

    // range.cc Range::intersectsNode.
    fn intersectsNode(&mut self, node: HostObjectRef) -> IDLResult<bool> {
        let index = self.Node(node)?;
        let snapshot = self.Snapshot()?;
        let Some(parent) = self.document.Node(index).Parent() else {
            // A root: intersects when the range is in its tree.
            let root_of = |mut n: usize| {
                while let Some(p) = self.document.Node(n).Parent() {
                    n = p;
                }
                n
            };
            let start = self.document.FindNodeById(snapshot.start.node_id);
            return Ok(start.is_some_and(|start| root_of(start) == index));
        };
        let position = self
            .document
            .Node(parent)
            .Children()
            .iter()
            .position(|&child| child == index)
            .expect("a child of its parent");
        let parent_id = self.document.Node(parent).Id();
        let before = DOMBoundaryPoint { node_id: parent_id, offset: position };
        let after = DOMBoundaryPoint { node_id: parent_id, offset: position + 1 };
        let (Ok(start_order), Ok(end_order)) = (
            self.document.CompareBoundaryPoints(before, snapshot.end),
            self.document.CompareBoundaryPoints(after, snapshot.start),
        ) else {
            return Ok(false);
        };
        Ok(start_order == Ordering::Less && end_order == Ordering::Greater)
    }

    // range.cc Range::toString.
    fn stringifier(&mut self) -> IDLResult<DOMString> {
        let units = self.document.RangeText(self.range).map_err(Exception)?;
        Ok(DOMString::FromUnits(&units))
    }
}
