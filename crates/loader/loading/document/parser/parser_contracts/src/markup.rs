//! Script-initiated markup parsing. All results identify nodes in the
//! supplied Document arena. Navigation has its own IDocumentParserEngine.
use dom::{
    dom_mutation::{DOMMutation, DOMMutationError},
    Document,
};

/// Return the detached fragment or the DOMParser document with the reserved
/// ID and requested MIME type. DOM owns the destination and checks the handle
/// before replacing children. An error must leave old children intact.
// Kept: the embedding selects the parser independently of navigation parsing.
pub trait IMarkupParserEngine {
    fn Parse(
        &self,
        document: &mut Document,
        mutation: &DOMMutation,
    ) -> Result<dom::Node, DOMMutationError>;
}

/// ParseHTMLFragmentInternal (fragment_parser.cc:49-81). The caller has
/// resolved the context element, including a ShadowRoot's host.
// Kept: embedders may replace fragment parsing alone.
pub trait IHTMLFragmentParserEngine {
    fn ParseFragment(
        &self,
        document: &mut Document,
        context: dom::Node,
        markup: &str,
    ) -> Result<dom::Node, DOMMutationError>;
}

/// DOMParser::ParseFromStringWithoutTrustedTypes (dom_parser.cc:34-61).
/// Create a detached document with the requested MIME type and node ID.
// Kept: script-created documents have independent parser selection.
pub trait IDOMParserEngine {
    fn ParseFromString(
        &self,
        document: &mut Document,
        mutation: &DOMMutation,
    ) -> Result<dom::Node, DOMMutationError>;
}

/// Document::SetContentFromDOMParser (document.cc:1978-2024). Fill the
/// supplied detached HTML document synchronously, without executing scripts.
// Kept: the caller can replace the inert parser independently of navigation and fragments.
pub trait IHTMLDocumentParserEngine {
    fn ParseInto(
        &self,
        document: &mut Document,
        target: dom::Node,
        html: &[u16],
    ) -> Result<(), DOMMutationError>;
}
