//! Parse directly in the caller's arena after context selection.
use crate::{
    document::{ParseDeclarativeShadowRoots, ParseHTMLFragmentUTF16WithPolicy},
    policy::ParserContentPolicy,
};
use dom::{dom_mutation::DOMMutationError, Document};
use parser_contracts::IHTMLFragmentParserEngine;

#[derive(Default)]
pub struct HTMLFragmentParserEngine;

impl IHTMLFragmentParserEngine for HTMLFragmentParserEngine {
    fn ParseFragment(
        &self,
        document: &mut Document,
        context: dom::Node,
        markup: &str,
    ) -> Result<dom::Node, DOMMutationError> {
        let context = context.Index(document).ok_or(DOMMutationError {
            kind: dom::error::DOMExceptionKind::InvalidArgument,
            message: "invalid fragment context",
        })?;
        let fragment = ParseInContext(
            document,
            context,
            markup,
            ParseDeclarativeShadowRoots::kDontParse,
        );
        Ok(document.NodeHandle(fragment))
    }
}

/// Same-arena mutations have an index already. The standalone parser
/// resolves foreign contexts before entering this shared path.
pub(crate) fn ParseInContext(
    document: &mut Document,
    context_index: usize,
    html: &str,
    parse_declarative_shadows: ParseDeclarativeShadowRoots,
) -> usize {
    // cpp: fragment_parser.cc:79-81.
    if let Some(owner) = document.Node(context_index).OwnerDocumentNode() {
        document.setAllowDeclarativeShadowRoots(
            owner,
            parse_declarative_shadows == ParseDeclarativeShadowRoots::kParse,
        );
    }
    ParseHTMLFragmentUTF16WithPolicy(
        document,
        context_index,
        &html.encode_utf16().collect::<Vec<_>>(),
        ParserContentPolicy::AllowScriptingContent,
        false,
    )
}
