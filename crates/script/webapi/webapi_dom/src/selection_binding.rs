//! Selection (idl/selection.idl, ImplementedAs=DomSelection): Blink
//! core/editing/dom_selection.cc at 6c1d401fcca5, over the frame's
//! selection owner (Interaction's FrameSelection), which the facade lends
//! as `SelectionHost` (today's `DOMSelectionHost` read / write / text
//! closures). The area never names Interaction.
//!
//! Every method borrows the shared DOM owner only while it reads or edits
//! the tree; the host is called with no borrow held, as the facade's
//! `__selection*` arms did.

use std::cell::RefCell;
use std::cmp::Ordering;

use dom::persistent_document::DOMNodeType;
use dom::{DOMBoundaryPoint, DOMRangeHandle, DOMStaticRange, Document, DOM};
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

use crate::idl::*;
use crate::range_binding::Exception as RangeException;

/// FrameSelection's selection in the DOM tree (SelectionInDomTree): the
/// anchor and focus boundary points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionPoints {
    pub anchor: DOMBoundaryPoint,
    pub focus: DOMBoundaryPoint,
}

/// The frame's selection owner and the Range wrappers, lent by the facade.
pub trait SelectionHost {
    /// FrameSelection::GetSelectionInDomTree; `None` when it is none.
    fn Read(&self) -> Option<SelectionPoints>;
    /// DomSelection::PrimaryRangeOrNull's source (dom_selection.cc:587-609):
    /// DocumentCachedRange, else CreateRangeFromSelectionEditor's
    /// VisibleSelection (ComputeVisibleSelectionInDomTree), as anchor and
    /// focus before shadow adjustment; `None` when it is none.
    fn ReadRange(&self) -> Option<SelectionPoints>;
    /// DomSelection::UpdateFrameSelection (`Some`) / FrameSelection::Clear
    /// (`None`).
    fn Write(&self, selection: Option<SelectionPoints>);
    /// DomSelection::toString: PlainText of the normalized selection.
    fn Text(&self) -> Vec<u16>;
    /// DomSelection::CreateRange: a new live Range wrapper.
    fn NewRange(&self, range: DOMStaticRange) -> IDLResult<HostObjectRef>;
    /// The live range of Range wrapper `id`.
    fn LiveRange(&self, id: u64) -> Option<DOMRangeHandle>;
}

/// One generated Selection member (the Window's one Selection object).
pub struct SelectionBinding<'a> {
    pub owner: &'a RefCell<DOM>,
    pub host: &'a dyn SelectionHost,
}

fn Point(node: HostObjectRef, offset: u32) -> DOMBoundaryPoint {
    DOMBoundaryPoint {
        node_id: node.id,
        offset: offset as usize,
    }
}

fn Node(point: DOMBoundaryPoint) -> HostObjectRef {
    HostObjectRef { id: point.node_id }
}

/// cpp: dom_selection.cc:898-929 ShadowAdjustedNode / ShadowAdjustedOffset
/// for the Window's Selection, whose tree scope is the Document: a position
/// inside a shadow tree (a text control's inner editor, a UA or author
/// shadow root) is retargeted to the shadow host's parent at the host's
/// index (TreeScope::AncestorInThisScope, then ParentOrShadowHostNode and
/// NodeIndex). A position already in the Document's scope is unchanged.
fn ShadowAdjustedPoint(document: &Document, point: DOMBoundaryPoint) -> Option<DOMBoundaryPoint> {
    let container = document.FindNodeById(point.node_id)?;
    // TreeScope::AncestorInThisScope (tree_scope.cc): climb through the
    // owner shadow hosts until the node is in the Document's tree scope.
    let mut adjusted = container;
    while document.IsInShadowTree(adjusted) {
        adjusted = document.OwnerShadowHost(adjusted)?;
    }
    if adjusted == container {
        return Some(point);
    }
    let parent = document.Node(adjusted).Parent()?;
    let index = document
        .Node(parent)
        .Children()
        .iter()
        .position(|&child| child == adjusted)?;
    Some(DOMBoundaryPoint {
        node_id: document.Node(parent).Id(),
        offset: index,
    })
}

impl SelectionBinding<'_> {
    fn Read<R>(&self, read: impl FnOnce(&Document) -> R) -> R {
        read(self.owner.borrow().GetDocument())
    }

    /// cpp: dom_selection.cc:687-706 CreateRangeFromSelectionEditor (or the
    /// cached range, dom_selection.cc:602-603): the visible selection's
    /// anchor and focus as the Document's Selection exposes them, each
    /// shadow-adjusted into the Document's tree scope. `None` when there is
    /// no selection or a point cannot be adjusted (crbug.com/595100).
    fn AdjustedPoints(&self) -> Option<SelectionPoints> {
        let selection = self.host.ReadRange()?;
        self.Read(|document| {
            Some(SelectionPoints {
                anchor: ShadowAdjustedPoint(document, selection.anchor)?,
                focus: ShadowAdjustedPoint(document, selection.focus)?,
            })
        })
    }

    /// DomSelection::PrimaryRangeOrNull / CreateRangeFromSelectionEditor:
    /// the selection's ordered range.
    fn PrimaryRange(&self) -> Option<DOMStaticRange> {
        let selection = self.AdjustedPoints()?;
        self.Read(|document| {
            crate::range::OrderedStaticRange(document, selection.anchor, selection.focus).ok()
        })
    }

    // Range::CheckNodeWOffset (range.cc): DocumentType nodes and offsets
    // past the node's length throw.
    fn CheckNodeWOffset(&self, point: DOMBoundaryPoint) -> IDLResult<()> {
        self.Read(|document| document.ValidateRangeBoundaryPoints(point, point))
            .map_err(RangeException)
    }

    // cpp: dom_selection.cc:931-936 IsValidForPosition: the node is in the
    // window's document and connected.
    fn IsValidForPosition(&self, node: Option<HostObjectRef>) -> bool {
        let Some(node) = node else {
            return true;
        };
        self.Read(|document| {
            document
                .FindNodeById(node.id)
                .is_some_and(|index| document.IsConnectedToDocument(index))
        })
    }

    fn Compare(&self, a: DOMBoundaryPoint, b: DOMBoundaryPoint) -> Option<Ordering> {
        self.Read(|document| document.CompareBoundaryPoints(a, b).ok())
    }

    // cpp: dom_selection.cc:224-246 rangeCount.
    fn RangeCount(&self) -> u32 {
        u32::from(self.PrimaryRange().is_some())
    }

    fn Collapsed(point: DOMBoundaryPoint) -> SelectionPoints {
        SelectionPoints {
            anchor: point,
            focus: point,
        }
    }

    // cpp: dom_selection.cc:368-449 setBaseAndExtent (the
    // SelectionSetBaseAndExtentNonNullNode-disabled branch: a null base
    // clears, a null extent collapses at the base).
    fn SetBaseAndExtent(
        &mut self,
        base_node: Option<HostObjectRef>,
        base_offset: u32,
        extent_node: Option<HostObjectRef>,
        extent_offset: u32,
    ) -> IDLResult<()> {
        let Some(base_node) = base_node else {
            self.host.Write(None);
            return Ok(());
        };
        let extent_offset = if extent_node.is_some() { extent_offset } else { 0 };
        let base = Point(base_node, base_offset);
        self.CheckNodeWOffset(base)?;
        let extent = extent_node.map(|node| Point(node, extent_offset));
        if let Some(extent) = extent {
            self.CheckNodeWOffset(extent)?;
        }
        if !self.IsValidForPosition(Some(base_node)) || !self.IsValidForPosition(extent_node) {
            return Ok(());
        }
        self.host.Write(Some(SelectionPoints {
            anchor: base,
            focus: extent.unwrap_or(base),
        }));
        Ok(())
    }

    // cpp: dom_selection.cc:298-360 collapseToEnd / collapseToStart.
    fn CollapseToBoundary(&mut self, end: bool) -> IDLResult<()> {
        let Some(range) = self.PrimaryRange() else {
            return Err(IDLException::DOM("InvalidStateError", "there is no selection."));
        };
        self.host
            .Write(Some(Self::Collapsed(if end { range.end } else { range.start })));
        Ok(())
    }
}

impl SelectionImpl for SelectionBinding<'_> {
    // cpp: dom_selection.cc:110-152: the range's start or end, by
    // IsAnchorFirstInSelection.
    // The range is built from the shadow-adjusted points
    // (CreateRangeFromSelectionEditor), so its ends never name a node inside
    // a shadow tree the Document's Selection cannot expose.
    fn anchorNode(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.PrimaryRange().and(self.AdjustedPoints()).map(|s| Node(s.anchor)))
    }

    fn anchorOffset(&self) -> IDLResult<u32> {
        Ok(self
            .PrimaryRange()
            .and(self.AdjustedPoints())
            .map_or(0, |s| s.anchor.offset as u32))
    }

    fn focusNode(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.PrimaryRange().and(self.AdjustedPoints()).map(|s| Node(s.focus)))
    }

    fn focusOffset(&self) -> IDLResult<u32> {
        Ok(self
            .PrimaryRange()
            .and(self.AdjustedPoints())
            .map_or(0, |s| s.focus.offset as u32))
    }

    // cpp: dom_selection.cc:170-183 isCollapsed.
    fn isCollapsed(&self) -> IDLResult<bool> {
        Ok(self.PrimaryRange().is_none_or(|range| range.Collapsed()))
    }

    fn rangeCount(&self) -> IDLResult<u32> {
        Ok(self.RangeCount())
    }

    // cpp: dom_selection.cc:185-199 type.
    fn r#type(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            if self.RangeCount() == 0 {
                "None"
            } else if self.host.Read().is_some_and(|s| s.anchor == s.focus) {
                "Caret"
            } else {
                "Range"
            }
            .into(),
        ))
    }

    // cpp: dom_selection.cc:587-609 getRangeAt.
    fn getRangeAt(&mut self, index: u32) -> IDLResult<HostObjectRef> {
        let range = self.PrimaryRange().filter(|_| index == 0).ok_or_else(|| {
            IDLException::DOM("IndexSizeError", format!("{index} is not a valid index."))
        })?;
        self.host.NewRange(range)
    }

    // cpp: dom_selection.cc:747-775 addRange: only into an empty selection,
    // only a range of this document that is connected.
    fn addRange(&mut self, range: HostObjectRef) -> IDLResult<()> {
        let Some(live) = self.host.LiveRange(range.id) else {
            return Err(IDLException::TypeError(
                "parameter 1 is not of type 'Range'.".into(),
            ));
        };
        let Some(range) = self.Read(|document| document.Range(&live)) else {
            return Ok(());
        };
        if !self.IsValidForPosition(Some(Node(range.start))) {
            return Ok(());
        }
        if self.RangeCount() == 0 {
            self.host.Write(Some(SelectionPoints {
                anchor: range.start,
                focus: range.end,
            }));
        }
        Ok(())
    }

    // cpp: dom_selection.cc:729-740 removeRange: the selection's range
    // clears it; another range throws NotFoundError
    // (SelectionRemoveRangeNotFoundError).
    fn removeRange(&mut self, range: HostObjectRef) -> IDLResult<()> {
        let removed = self
            .host
            .LiveRange(range.id)
            .and_then(|live| self.Read(|document| document.Range(&live)));
        if removed.is_some() && removed == self.PrimaryRange() {
            self.host.Write(None);
            return Ok(());
        }
        Err(IDLException::DOM("NotFoundError", "Range not found."))
    }

    fn removeAllRanges(&mut self) -> IDLResult<()> {
        self.host.Write(None);
        Ok(())
    }

    fn empty(&mut self) -> IDLResult<()> {
        self.host.Write(None);
        Ok(())
    }

    // cpp: dom_selection.cc:248-296 collapse (and setPosition).
    fn collapse(&mut self, node: Option<HostObjectRef>, offset: u32) -> IDLResult<()> {
        let Some(node) = node else {
            self.host.Write(None);
            return Ok(());
        };
        let point = Point(node, offset);
        self.CheckNodeWOffset(point)?;
        if !self.IsValidForPosition(Some(node)) {
            return Ok(());
        }
        self.host.Write(Some(Self::Collapsed(point)));
        Ok(())
    }

    fn collapseToStart(&mut self) -> IDLResult<()> {
        self.CollapseToBoundary(false)
    }

    fn collapseToEnd(&mut self) -> IDLResult<()> {
        self.CollapseToBoundary(true)
    }

    // cpp: dom_selection.cc:516-585 extend.
    fn extend(&mut self, node: HostObjectRef, offset: u32) -> IDLResult<()> {
        if !self.IsValidForPosition(Some(node)) {
            return Ok(());
        }
        let Some(selection) = self.PrimaryRange().and(self.host.Read()) else {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "This Selection object doesn't have any Ranges.",
            ));
        };
        let new_focus = Point(node, offset);
        self.CheckNodeWOffset(new_focus)?;
        let old_anchor = selection.anchor;
        // 5. A focus in another root collapses at the new focus.
        let same_root = self.Read(|document| {
            // Node::TreeRoot.
            let root = |id: u64| {
                let mut node = document.FindNodeById(id)?;
                while let Some(parent) = document.Node(node).Parent() {
                    node = parent;
                }
                Some(node)
            };
            root(old_anchor.node_id) == root(new_focus.node_id)
        });
        if !same_root || self.Compare(old_anchor, new_focus).is_none() {
            self.host.Write(Some(Self::Collapsed(new_focus)));
            return Ok(());
        }
        // 6-8. The range orders oldAnchor and newFocus; the selection keeps
        // its direction (Collapse(old_anchor).Extend(new_focus)).
        self.host.Write(Some(if old_anchor == new_focus {
            Self::Collapsed(new_focus)
        } else {
            SelectionPoints {
                anchor: old_anchor,
                focus: new_focus,
            }
        }));
        Ok(())
    }

    fn setBaseAndExtent(
        &mut self,
        base_node: Option<HostObjectRef>,
        base_offset: u32,
        extent_node: Option<HostObjectRef>,
        extent_offset: u32,
    ) -> IDLResult<()> {
        self.SetBaseAndExtent(base_node, base_offset, extent_node, extent_offset)
    }

    // cpp: dom_selection.cc:868-873 selectAllChildren:
    // setBaseAndExtent(n, 0, n, n->CountChildren()).
    fn selectAllChildren(&mut self, node: HostObjectRef) -> IDLResult<()> {
        let count = self.Read(|document| {
            document
                .FindNodeById(node.id)
                .map_or(0, |index| document.Node(index).Children().len() as u32)
        });
        self.SetBaseAndExtent(Some(node), 0, Some(node), count)
    }

    // cpp: dom_selection.cc:777-805 deleteFromDocument: the selected
    // range's deleteContents.
    fn deleteFromDocument(&mut self) -> IDLResult<()> {
        let Some(range) = self.PrimaryRange() else {
            return Ok(());
        };
        let mut owner = self.owner.borrow_mut();
        let document = owner.GetDocumentMut();
        let handle = document.CreateRange(range.start, range.end).map_err(RangeException)?;
        let result = document.DeleteRangeContents(&handle).map_err(RangeException);
        document.DisposeRange(&handle);
        result
    }

    // cpp: dom_selection.cc:807-866 containsNode.
    fn containsNode(&mut self, node: HostObjectRef, allow_partial: bool) -> IDLResult<bool> {
        let Some(range) = self.PrimaryRange() else {
            return Ok(false);
        };
        let Some((parent, index, is_text)) = self.Read(|document| {
            let node = document.FindNodeById(node.id)?;
            let parent = document.Node(node).Parent()?;
            let index = document.Node(parent).Children().iter().position(|&c| c == node)?;
            Some((
                document.Node(parent).Id(),
                index,
                document.Node(node).Type() == DOMNodeType::kText,
            ))
        }) else {
            return Ok(false);
        };
        let before = DOMBoundaryPoint {
            node_id: parent,
            offset: index,
        };
        let after = DOMBoundaryPoint {
            node_id: parent,
            offset: index + 1,
        };
        let (Some(start_cmp), Some(end_cmp), Some(after_end), Some(after_start)) = (
            self.Compare(before, range.start),
            self.Compare(after, range.end),
            self.Compare(before, range.end),
            self.Compare(after, range.start),
        ) else {
            return Ok(false);
        };
        if start_cmp != Ordering::Less && end_cmp != Ordering::Greater {
            return Ok(true);
        }
        if after_end == Ordering::Greater || after_start == Ordering::Less {
            return Ok(false);
        }
        Ok(allow_partial || is_text)
    }

    // cpp: dom_selection.cc:875-896 toString.
    fn stringifier(&mut self) -> IDLResult<DOMString> {
        Ok(DOMString::Units(self.host.Text().into()))
    }

    // cpp: dom_selection.cc:201-222 direction. The host keeps no
    // directional flag: a caret or no selection is "none", otherwise the
    // anchor / focus order.
    fn direction(&self) -> IDLResult<DOMString> {
        let direction = match self.host.Read() {
            None => "none",
            Some(s) if s.anchor == s.focus => "none",
            Some(s) => match self.Compare(s.anchor, s.focus) {
                Some(Ordering::Greater) => "backward",
                Some(_) => "forward",
                None => "none",
            },
        };
        Ok(DOMString::Text(direction.into()))
    }

    fn baseNode(&self) -> IDLResult<Option<HostObjectRef>> {
        self.anchorNode()
    }

    fn baseOffset(&self) -> IDLResult<u32> {
        self.anchorOffset()
    }

    fn extentNode(&self) -> IDLResult<Option<HostObjectRef>> {
        self.focusNode()
    }

    fn extentOffset(&self) -> IDLResult<u32> {
        self.focusOffset()
    }
}

/// Dispatch one generated Selection member. The facade calls it with no
/// Document borrow held.
pub fn DispatchSelection(
    owner: &RefCell<DOM>,
    host: &dyn SelectionHost,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = SelectionBinding { owner, host };
    DispatchSelection_(&mut binding, operation, member, arguments)
}

#[allow(non_snake_case)]
fn DispatchSelection_(
    binding: &mut SelectionBinding<'_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    crate::idl::DispatchSelection(binding, operation, member, arguments)
}
