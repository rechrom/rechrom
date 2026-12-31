//! Standalone script hosts have an exclusive DOM borrow and no frame.
//! Page Windows use their own IDocumentEngine and its injected parser.
use dom::{dom_mutation::DOMMutation, DOM};
use html_parser::markup_fragment::ParseInnerHTMLFragment;

/// Share the DOM transaction with the resident Document. Resolve defaults
/// only if this mutation actually requests markup parsing.
pub fn ApplyDOMTreeMutation(owner: &mut DOM, mutation: &DOMMutation) {
    owner
        .ApplyMutationWithFragmentParser(mutation, ParseInnerHTMLFragment)
        .unwrap_or_else(|error| std::panic::panic_any(error));
}
