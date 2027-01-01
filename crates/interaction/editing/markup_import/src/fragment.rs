//! serialization.cc:468-527. Parse complete InsertHTML or generated PNG markup.
//! The strict clipboard path runs the staging lifecycle in staging.rs.
use html_parser::{markup_fragment, parser::parser_content_policy::ParserContentPolicy};
use interaction_editing_core::core::editing::{
    editing_owners::InteractionDocument,
    serializers::selection_markup::{FragmentError, RetainedFragment},
};

pub(super) fn Parse(
    document: &InteractionDocument,
    markup: &[u16],
    policy: ParserContentPolicy,
) -> Result<RetainedFragment, FragmentError> {
    let mut owner = document.borrow_mut();
    let native = owner.GetDocumentMut();
    if !native.IsActive() {
        return Err(FragmentError::DocumentChanged);
    }
    let identity = native.RootHandle().Identity();
    let root = markup_fragment::CreateFragmentFromMarkupWithContext(
        native,
        markup,
        0,
        markup.len(),
        "",
        policy,
        false,
    )
    .map_err(|_| FragmentError::InvalidOffsets)?
    .ok_or(FragmentError::ParseFailed)?;
    Ok(RetainedFragment {
        root: native.Node(root).Id(),
        document: document.clone(),
        identity,
    })
}
