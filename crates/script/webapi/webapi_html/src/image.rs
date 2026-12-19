//! HTMLImageElement attribute reads (Blink core/html/html_image_element.cc
//! complete / naturalWidth / naturalHeight / currentSrc), moved from the
//! image arm of `DOMJavaScriptBindings::get` in
//! crates/script/webapi/webapi/src/dom_bindings.rs. The image loader and the
//! responsive-image selection stay on their `dom` owners.

use dom::persistent_document::DOMNode;
use dom::Document;
use javascript::javascript_runtime::{HostResult, HostValue};
use webapi_bindings::host_result::value;

/// HTMLImageElement::complete for the `<img>` node `index`.
pub fn ImageComplete(document: &Document, index: usize) -> bool {
    document.EnsureHTMLImageLoader(index).ImageComplete()
}

/// HTMLImageElement naturalWidth / naturalHeight for the `<img>` node
/// `index`: the image's natural size for the selected candidate's density,
/// (0, 0) without image metadata.
pub fn ImageNaturalSize(document: &Document, index: usize) -> (f64, f64) {
    let loader = document.EnsureHTMLImageLoader(index);
    let selection = document.ResponsiveImageSelectionFor(index);
    let image = loader.GetContent().and_then(|content| content.Metadata());
    image.map_or((0.0, 0.0), |image| {
        let size = image
            .NaturalSizeForCandidate(true, selection.and_then(|selection| selection.density));
        (size.0, size.1)
    })
}

/// HTMLImageElement::width() / height() without a LayoutObject
/// (html_image_element.cc:674-684, 695-705): the `width` / `height`
/// attribute when it parses as a non-negative integer, else
/// ImageLoader::DensityCorrectedNaturalSize(1), the natural size at density 1.
pub fn ImageDimensionWithoutLayoutBox(document: &Document, index: usize, name: &str) -> u32 {
    if let Some(value) = document
        .Node(index)
        .FindAttribute(name)
        .and_then(|attribute| dom::html_parser_idioms::ParseHTMLNonNegativeInteger(&attribute.value))
    {
        return value;
    }
    let loader = document.EnsureHTMLImageLoader(index);
    let size = loader
        .GetContent()
        .and_then(|content| content.Metadata())
        .map_or((0.0, 0.0), |image| image.NaturalSizeForCandidate(true, Some(1.0)));
    if name == "width" {
        size.0 as u32
    } else {
        size.1 as u32
    }
}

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
    document.EnsureHTMLImageLoader(index);
    Some(match member {
        "complete" => value(HostValue::Boolean(ImageComplete(document, index))),
        "naturalWidth" => value(HostValue::Number(ImageNaturalSize(document, index).0)),
        "naturalHeight" => value(HostValue::Number(ImageNaturalSize(document, index).1)),
        "currentSrc" => value(HostValue::String(document.ImageCurrentSrc(index))),
        _ => return None,
    })
}
