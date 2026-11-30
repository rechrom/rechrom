//! Range operations (Blink core/dom/range.cc) over the DOM-owned live
//! boundaries, moved from crates/webapi/webapi/src/dom_bindings/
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
