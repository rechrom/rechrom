//! Range operations (Blink core/dom/range.cc) over the DOM-owned live
//! boundaries, moved from crates/script/webapi/webapi/src/dom_bindings/
//! range_selection.rs. The Range wrapper (interaction's ScriptNativeObject)
//! and the DOMSelection projection over Interaction's FrameSelection stay in
//! the facade; it resolves the wrapper to the `dom::DOMRangeHandle` and calls
//! here.

use dom::persistent_document::DOMNodeType;
use dom::{DOMBoundaryPoint, DOMRangeError, DOMRangeHandle, DOMStaticRange, Document};
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::host_result::{type_error, value};

use crate::dom_exception::ThrowRangeError;

/// The boundary point after the last child (or code unit) of `node`
/// (Range::selectNodeContents' end).
pub fn NodeContentsEnd(document: &Document, node: usize) -> DOMBoundaryPoint {
    let value = document.Node(node);
    let offset = if matches!(
        value.Type(),
        DOMNodeType::kText | DOMNodeType::kComment | DOMNodeType::kProcessingInstruction
    ) {
        document.CharacterDataUTF16(node).len()
    } else {
        value.Children().len()
    };
    DOMBoundaryPoint {
        node_id: value.Id(),
        offset,
    }
}

/// The ordered static range between a selection's anchor and focus.
pub fn OrderedStaticRange(
    document: &Document,
    anchor: DOMBoundaryPoint,
    focus: DOMBoundaryPoint,
) -> Result<DOMStaticRange, DOMRangeError> {
    document.ValidateRangeBoundaryPoints(anchor, focus)?;
    let order = document.CompareBoundaryPoints(anchor, focus)?;
    let (start, end) = if order == std::cmp::Ordering::Greater {
        (focus, anchor)
    } else {
        (anchor, focus)
    };
    Ok(DOMStaticRange { start, end })
}

/// The Range members (`__range*`) on the live range `range`. `None` for
/// other members.
pub fn CallRange(
    document: &mut Document,
    range: &DOMRangeHandle,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let result = match member {
        "__rangeSnapshot" => {
            let Some(range) = document.Range(range) else {
                return Some(ThrowRangeError(DOMRangeError::WrongDocument));
            };
            HostValue::Record(vec![
                (
                    "startContainer".into(),
                    HostValue::Object(HostObjectRef {
                        id: range.start.node_id,
                    }),
                ),
                (
                    "startOffset".into(),
                    HostValue::Number(range.start.offset as f64),
                ),
                (
                    "endContainer".into(),
                    HostValue::Object(HostObjectRef {
                        id: range.end.node_id,
                    }),
                ),
                (
                    "endOffset".into(),
                    HostValue::Number(range.end.offset as f64),
                ),
                ("collapsed".into(), HostValue::Boolean(range.Collapsed())),
            ])
        }
        "__rangeSelectNode" => {
            let [HostValue::Object(node)] = arguments else {
                return Some(type_error("Range node required"));
            };
            let Some(node) = document.FindNodeById(node.id) else {
                return Some(ThrowRangeError(DOMRangeError::MissingNode));
            };
            let Some(parent) = document.Node(node).Parent() else {
                return Some(ThrowRangeError(DOMRangeError::InvalidNodeType));
            };
            let index = document
                .Node(parent)
                .Children()
                .iter()
                .position(|child| *child == node)
                .expect("Range node retains its parent child identity");
            let parent = document.Node(parent).Id();
            if let Err(error) = document.SetRange(
                range,
                DOMBoundaryPoint {
                    node_id: parent,
                    offset: index,
                },
                DOMBoundaryPoint {
                    node_id: parent,
                    offset: index + 1,
                },
            ) {
                return Some(ThrowRangeError(error));
            }
            HostValue::default()
        }
        "__rangeSelectNodeContents" => {
            let [HostValue::Object(node)] = arguments else {
                return Some(type_error("Range node required"));
            };
            let Some(node) = document.FindNodeById(node.id) else {
                return Some(ThrowRangeError(DOMRangeError::MissingNode));
            };
            let start = DOMBoundaryPoint {
                node_id: document.Node(node).Id(),
                offset: 0,
            };
            let end = NodeContentsEnd(document, node);
            if let Err(error) = document.SetRange(range, start, end) {
                return Some(ThrowRangeError(error));
            }
            HostValue::default()
        }
        "__rangeCollapse" => {
            let [HostValue::Boolean(to_start)] = arguments else {
                return Some(type_error("Range collapse requires a boolean"));
            };
            let Some(snapshot) = document.Range(range) else {
                return Some(ThrowRangeError(DOMRangeError::WrongDocument));
            };
            let point = if *to_start {
                snapshot.start
            } else {
                snapshot.end
            };
            if let Err(error) = document.SetRange(range, point, point) {
                return Some(ThrowRangeError(error));
            }
            HostValue::default()
        }
        "__rangeSetStart" | "__rangeSetEnd" => {
            let [HostValue::Object(node), HostValue::Number(offset)] = arguments else {
                return Some(type_error("Range boundary required"));
            };
            if !offset.is_finite() || *offset < 0.0 {
                return Some(ThrowRangeError(DOMRangeError::InvalidOffset));
            }
            let point = DOMBoundaryPoint {
                node_id: node.id,
                offset: *offset as usize,
            };
            let changed = if member == "__rangeSetStart" {
                document.SetRangeStart(range, point)
            } else {
                document.SetRangeEnd(range, point)
            };
            if let Err(error) = changed {
                return Some(ThrowRangeError(error));
            }
            HostValue::default()
        }
        "__rangeDeleteContents" => {
            if let Err(error) = document.DeleteRangeContents(range) {
                return Some(ThrowRangeError(error));
            }
            HostValue::default()
        }
        _ => return None,
    };
    Some(value(result))
}

/// Range::createContextualFragment (Chromium core/dom/range.cc:1001-1054 at
/// 6c1d401f): steps 2-6 choose the context element (the start container
/// when it is an element, else its parent element; none for a Document or
/// DocumentFragment start at offset 0; the body, else the document
/// element, for none or <html>), then CreateContextualFragment
/// (core/html/parser/fragment_parser.cc:285-331) parses `markup` with it
/// into a new DocumentFragment of the range's document. Answers the two DOM
/// mutations (kCreateFragment, then the fragment parser's kSetInnerHTML
/// whose `source_node_id` is the context element) and the new fragment's
/// node id.
pub fn CreateContextualFragment(
    document: &Document,
    range: &DOMRangeHandle,
    markup: String,
) -> Result<(Vec<dom::dom_mutation::DOMMutation>, u64), HostResult> {
    use dom::dom_mutation::{DOMMutation, DOMMutationType};
    let Some(start) = document.Range(range).map(|range| range.start) else {
        return Err(type_error("The range has no live boundary points."));
    };
    let Some(node) = document.FindNodeById(start.node_id) else {
        return Err(type_error("The range has no live boundary points."));
    };
    let start_type = document.Node(node).Type();
    let element = if start.offset == 0
        && matches!(start_type, DOMNodeType::kDocument | DOMNodeType::kDocumentFragment)
    {
        None
    } else if start_type == DOMNodeType::kElement {
        Some(node)
    } else {
        document
            .Node(node)
            .Parent()
            .filter(|parent| document.Node(*parent).Type() == DOMNodeType::kElement)
    };
    let element = match element {
        Some(element) if !document.Node(element).IsHTMLElement("html") => Some(element),
        // Optimization over spec (range.cc:1036-1046): the existing
        // <body>; without one the document element stands in for the new
        // HTMLBodyElement Blink creates.
        _ => document.DocumentElement().map(|root| {
            document
                .Node(root)
                .Children()
                .iter()
                .copied()
                .find(|child| document.Node(*child).IsHTMLElement("body"))
                .unwrap_or(root)
        }),
    };
    let owner = match document.Node(node).OwnerDocumentNode() {
        Some(owner) => owner.Id(),
        None => document.Node(node).Id(),
    };
    let fragment = document.NextNodeId();
    let create = DOMMutation {
        mutation_type: DOMMutationType::kCreateFragment,
        target_node_id: owner,
        child_node_id: fragment,
        ..Default::default()
    };
    let parse = DOMMutation {
        mutation_type: DOMMutationType::kSetInnerHTML,
        target_node_id: fragment,
        source_node_id: element.map_or(0, |element| document.Node(element).Id()),
        value: markup,
        ..Default::default()
    };
    Ok((vec![create, parse], fragment))
}
