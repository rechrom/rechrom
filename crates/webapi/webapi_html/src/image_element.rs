//! HTMLImageElement (Blink core/html/html_image_element.cc) behind the
//! generated `HTMLImageElementImpl` (idl/html_image_element.idl).
//!
//! Bound here: the plain [Reflect] attributes and the image-loader reads of
//! `image` (complete, naturalWidth / naturalHeight, currentSrc). [URL]
//! reflection needs the document's base URL resolution, the
//! limited-to-known-values attributes (crossOrigin, referrerPolicy,
//! decoding, fetchPriority, loading) their ReflectOnly tables, and width /
//! height / x / y layout; they keep their hand-written paths.

use webapi_bindings::idl::{DOMString, IDLResult};

use crate::bindings::{reflect_boolean, reflect_string, HTMLElementBinding};
use crate::idl::HTMLImageElementImpl;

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
}
