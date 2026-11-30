//! HTMLImageElement attribute reads (Blink core/html/html_image_element.cc
//! complete / naturalWidth / naturalHeight / currentSrc), moved from the
//! image arm of `DOMJavaScriptBindings::get` in
//! crates/webapi/webapi/src/dom_bindings.rs. The image loader and the
//! responsive-image selection stay on their `dom` owners.

use dom::persistent_document::DOMNode;
use dom::Document;
use javascript::javascript_runtime::{HostResult, HostValue};
use webapi_bindings::host_result::value;

/// HTMLImageElement getters for the `<img>` node `index`. `None` for other
/// nodes and members.
// cpp: webapi/dom_bindings.cc:391-411
pub fn GetImageAttribute(
    document: &Document,
    index: usize,
    node: &DOMNode,
    member: &str,
) -> Option<HostResult> {
    if !node.IsHTMLElement("img") {
        return None;
    }
    // The loader is ensured for every member read on an <img>, as before
    // the move (EnsureHTMLImageLoader creates it lazily).
    let loader = document.EnsureHTMLImageLoader(index);
    let selection = document.ResponsiveImageSelectionFor(index);
    let image = loader.GetContent().and_then(|content| content.Metadata());
    Some(match member {
        "complete" => value(HostValue::Boolean(loader.ImageComplete())),
        "naturalWidth" => value(HostValue::Number(image.map_or(0.0, |image| {
            image
                .NaturalSizeForCandidate(true, selection.and_then(|selection| selection.density))
                .0
        }))),
        "naturalHeight" => value(HostValue::Number(image.map_or(0.0, |image| {
            image
                .NaturalSizeForCandidate(true, selection.and_then(|selection| selection.density))
                .1
        }))),
        "currentSrc" => value(HostValue::String(document.ImageCurrentSrc(index))),
        _ => return None,
    })
}
