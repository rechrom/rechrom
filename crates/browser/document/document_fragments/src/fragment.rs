//! serialization.cc:468-527. Parse complete InsertHTML or generated PNG markup.
//! The strict clipboard path runs the staging lifecycle in staging.rs.
use super::FragmentError;
use html_parser::{markup_fragment, parser::parser_content_policy::ParserContentPolicy};

pub(super) fn Parse(
    native: &mut dom::Document,
    markup: &[u16],
    policy: ParserContentPolicy,
) -> Result<usize, FragmentError> {
    markup_fragment::CreateFragmentFromMarkupWithContext(
        native,
        markup,
        0,
        markup.len(),
        "",
        policy,
        false,
    )
    .map_err(|_| FragmentError::InvalidOffsets)?
    .ok_or(FragmentError::ParseFailed)
}
