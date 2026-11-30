//! Element geometry reads (Blink core/dom/element.cc getClientRects,
//! getBoundingClientRect), moved from the `clientRects` arm of
//! `DOMJavaScriptBindings::CallDOMService` in
//! crates/webapi/webapi/src/dom_bindings/services.rs. Layout is reached only
//! through the `doors::ReadElementGeometry` door.

use javascript::javascript_runtime::{HostObjectId, HostValue};

use crate::doors::ReadElementGeometry;

/// The element's client rects as the internal numeric snapshot the
/// unchanged WebIDL DOMRect / DOMRectList wrappers consume.
// cpp: webapi/dom_bindings.cc:611-621
pub fn ClientRects(read: Option<&mut ReadElementGeometry>, receiver: HostObjectId) -> HostValue {
    let rects = read.map(|read| read(receiver)).unwrap_or_default();
    // These are internal numeric snapshots consumed immediately by the
    // unchanged WebIDL DOMRect wrapper. Keep them GC-owned instead of
    // registering fresh permanent host records/proxies on each read.
    let mut fields = Vec::with_capacity(rects.len() + 1);
    fields.push(("length".into(), HostValue::Number(rects.len() as f64)));
    for (index, rect) in rects.into_iter().enumerate() {
        fields.push((
            index.to_string(),
            HostValue::Record(vec![
                ("x".into(), HostValue::Number(rect.x)),
                ("y".into(), HostValue::Number(rect.y)),
                ("width".into(), HostValue::Number(rect.width)),
                ("height".into(), HostValue::Number(rect.height)),
            ]),
        ));
    }
    HostValue::Record(fields)
}

/// One used layout metric through the `doors::ReadUsedMetric` door; 0 when
/// unavailable, as Element.offsetWidth etc. read without a box.
pub fn UsedMetric(
    read: Option<&mut crate::doors::ReadUsedMetric>,
    receiver: HostObjectId,
    name: Option<&HostValue>,
) -> f64 {
    match (name, read) {
        (Some(HostValue::String(name)), Some(read)) => read(receiver, name).unwrap_or(0.0),
        _ => 0.0,
    }
}
