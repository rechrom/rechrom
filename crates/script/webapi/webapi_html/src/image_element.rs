//! HTMLImageElement (Blink core/html/html_image_element.cc) behind the
//! generated `HTMLImageElementImpl` (idl/html_image_element.idl).
//!
//! Bound here: the [Reflect] attributes (src through the generated [URL]
//! reflection), the image-loader reads of `image` (complete, naturalWidth /
//! naturalHeight, currentSrc), width / height (their setters and the
//! no-LayoutObject getter branch; the facade answers a rendered image's
//! layout box size) and the Image() legacy factory function. The
//! limited-to-known-values attributes (crossOrigin, referrerPolicy,
//! decoding, fetchPriority, loading) and x / y are not exposed yet.

use javascript::javascript_runtime::HostObjectRef;
use webapi_bindings::idl::{DOMString, IDLResult};

use crate::bindings::{reflect_boolean, reflect_string, CreateElementWithAttributes, HTMLElementBinding};
use crate::idl::{HTMLAudioElementImpl, HTMLImageElementImpl};

// Element::SetUnsignedIntegralAttribute's value (a value above
// 2147483647 sets the default, 0).
fn UnsignedAttribute(value: u32) -> DOMString {
    DOMString::Text(if value > i32::MAX as u32 { 0 } else { value }.to_string())
}

impl HTMLImageElementImpl for HTMLElementBinding<'_> {
    reflect_string! {
        alt / setAlt = "alt",
        srcset / setSrcset = "srcset",
        sizes / setSizes = "sizes",
        useMap / setUseMap = "usemap",
        name / setName = "name",
        align / setAlign = "align",
        border / setBorder = "border",
    }
    reflect_boolean! {
        isMap / setIsMap = "ismap",
    }

    // cpp: html_image_element.cc complete / naturalWidth / naturalHeight /
    // currentSrc over the element's ImageLoader and selected source.
    fn complete(&self) -> IDLResult<bool> {
        Ok(crate::image::ImageComplete(self.document, self.index))
    }
    fn naturalWidth(&self) -> IDLResult<u32> {
        Ok(crate::image::ImageNaturalSize(self.document, self.index).0 as u32)
    }
    fn naturalHeight(&self) -> IDLResult<u32> {
        Ok(crate::image::ImageNaturalSize(self.document, self.index).1 as u32)
    }
    fn currentSrc(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.document.ImageCurrentSrc(self.index)))
    }

    // cpp: html_image_element.cc:668-708 width() / height(). With a layout
    // box the facade answers first (LayoutBoxWidth / LayoutBoxHeight through
    // the Page's UpdateStyleAndLayoutForNode door,
    // `HTMLHostAttribute`); this is the !GetLayoutObject() branch: the
    // attribute's non-negative integer, else the natural size at density 1.
    fn width(&self) -> IDLResult<u32> {
        Ok(crate::image::ImageDimensionWithoutLayoutBox(self.document, self.index, "width"))
    }
    fn height(&self) -> IDLResult<u32> {
        Ok(crate::image::ImageDimensionWithoutLayoutBox(self.document, self.index, "height"))
    }
    // cpp: html_image_element.cc setWidth / setHeight:
    // SetUnsignedIntegralAttribute.
    fn setWidth(&mut self, value: u32) -> IDLResult<()> {
        self.SetAttribute("width", UnsignedAttribute(value))
    }
    fn setHeight(&mut self, value: u32) -> IDLResult<()> {
        self.SetAttribute("height", UnsignedAttribute(value))
    }

    // cpp: html_image_element.cc:153-175 CreateForJSConstructor: a new
    // <img> in the Window's document, setWidth / setHeight
    // (html_image_element.cc:859-861: SetUnsignedIntegralAttribute) for
    // the given dimensions.
    fn Image(&mut self, width: Option<u32>, height: Option<u32>) -> IDLResult<HostObjectRef> {
        let mut attributes = Vec::new();
        if let Some(width) = width {
            attributes.push(("width", UnsignedAttribute(width)));
        }
        if let Some(height) = height {
            attributes.push(("height", UnsignedAttribute(height)));
        }
        CreateElementWithAttributes(self, "img", &attributes)
    }
}

impl HTMLAudioElementImpl for HTMLElementBinding<'_> {
    // cpp: core/html/media/html_audio_element.cc CreateForJSConstructor: a
    // new <audio> with preload="auto", and src when given.
    fn Audio(&mut self, src: Option<DOMString>) -> IDLResult<HostObjectRef> {
        let mut attributes = vec![("preload", DOMString::Text("auto".into()))];
        if let Some(src) = src {
            attributes.push(("src", src));
        }
        CreateElementWithAttributes(self, "audio", &attributes)
    }
}
