//! serialization.cc (CreateFragmentFromMarkup, CreateFragmentFromText,
//! CreateMarkup) and FrameSelection::SelectedHTMLForClipboard over the
//! frame's live Document owner. The retained fragment names a node in the
//! same canonical DocumentFragment arena; parsing and text creation allocate
//! into it.

use crate::core::editing::commands::editing_document::{
    EditingDOMMutationEmitter as InteractionDOMMutationEmitter,
    EditingDocumentOwner as InteractionDocument,
};
use dom::persistent_document::{DOMAttribute, DOMNamespace, PersistentDocument};
use crate::core::editing::serializers::serialization::{
    self, TextFragmentContext,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FragmentError {
    InvalidSelection,
    InvalidOffsets,
    ParseFailed,
    DocumentChanged,
    RequiresStyleSanitization,
    UnsupportedResource,
}
#[derive(Clone)]
pub struct RetainedFragment {
    pub root: u64,
    pub document: InteractionDocument,
    pub identity: u128,
}
impl RetainedFragment {
    pub fn IsCurrent(&self) -> bool {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document.IsActive()
            && document.RootHandle().Identity() == self.identity
            && document.FindNodeById(self.root).is_some()
    }
}
/// InsertCommands::ExecuteInsertElement allocates an actual detached native
/// element; attribute strings never pass through the HTML parser.
pub fn CreateFragmentFromElement(
    document: &InteractionDocument,
    tag: &str,
    attribute: &str,
    value: &str,
) -> Result<RetainedFragment, FragmentError> {
    let mut owner = document.borrow_mut();
    let native = owner.GetDocumentMut();
    if !native.IsActive() {
        return Err(FragmentError::DocumentChanged);
    }
    let identity = native.RootHandle().Identity();
    let root = native.CreateDocumentFragment();
    let element = native.CreateElement(DOMNamespace::kHTML, tag.into(), Vec::new());
    if !value.is_empty() {
        native.SetAttribute(
            element,
            DOMAttribute {
                local_name: attribute.into(),
                value: value.into(),
                ..Default::default()
            },
        );
    }
    native.AppendChild(root, element);
    Ok(RetainedFragment {
        root: native.Node(root).Id(),
        document: document.clone(),
        identity,
    })
}
pub fn FragmentTextContentWithBreaks(fragment: &RetainedFragment) -> Vec<u16> {
    let owner = fragment.document.borrow();
    let document = owner.GetDocument();
    fn append(document: &PersistentDocument, index: usize, text: &mut Vec<u16>) {
        let node = document.Node(index);
        if node.Type() == dom::DOMNodeType::kText {
            text.extend_from_slice(&document.CharacterDataUTF16(index));
        } else if node.IsHTMLElement("br") {
            text.push(10);
        } else {
            for child in node.Children() {
                append(document, *child, text);
            }
        }
    }
    let mut text = Vec::new();
    if let Some(root) = document.FindNodeById(fragment.root) {
        append(document, root, &mut text);
    }
    text
}
/// The caller obtains this context from FrameSelection::CompositionText after
/// lifecycle preparation. Detached fragment construction does not execute script
/// or enter undo history; ReplaceSelection inserts its existing nodes through
/// CompositeEditCommand and the synchronous mutation emitter.
pub fn CreateFragmentFromText(
    document: &InteractionDocument,
    _emit: &InteractionDOMMutationEmitter,
    context: &TextFragmentContext<u64>,
    text: &[u16],
) -> Result<RetainedFragment, FragmentError> {
    let mut owner = document.borrow_mut();
    let native = owner.GetDocumentMut();
    if !native.IsActive() {
        return Err(FragmentError::DocumentChanged);
    }
    let identity = native.RootHandle().Identity();
    let context = TextFragmentContext {
        richly_editable: context.richly_editable,
        preserve_newlines: context.preserve_newlines,
        default_paragraph_separator: context.default_paragraph_separator,
        enclosing_block_to_clone: match context.enclosing_block_to_clone {
            Some(node) => Some(
                native
                    .FindNodeById(node)
                    .ok_or(FragmentError::InvalidSelection)?,
            ),
            None => None,
        },
    };
    let root =
        serialization::CreateFragmentFromText(native, &context, text);
    Ok(RetainedFragment {
        root: native.Node(root).Id(),
        document: document.clone(),
        identity,
    })
}
/// Source serialization.cc:468–527. Parser policy removes scripts, plug-ins and
/// scripting attributes while preserving native node, attribute and WTF-16 owners.
/// Strict clipboard sanitization is a separate staging lifecycle operation; this
/// primitive deliberately exposes only the inert parser policy.
pub fn CreateFragmentFromMarkup(
    document: &InteractionDocument,
    markup: &[u16],
    start: usize,
    end: usize,
    base_url: &str,
) -> Result<RetainedFragment, FragmentError> {
    CreateFragmentFromMarkupPolicy(
        document,
        markup,
        start,
        end,
        base_url,
        html_parser::parser::parser_content_policy::ParserContentPolicy::DisallowScriptingAndPluginContent,
    )
}
/// InsertHTML uses serialization.h's default AllowScriptingContent policy;
/// clipboard imports retain their separate inert/sanitized parser policy.
pub fn CreateFragmentForInsertHTML(
    document: &InteractionDocument,
    markup: &[u16],
) -> Result<RetainedFragment, FragmentError> {
    CreateFragmentFromMarkupPolicy(
        document,
        markup,
        0,
        markup.len(),
        "",
        html_parser::parser::parser_content_policy::ParserContentPolicy::AllowScriptingContent,
    )
}
fn CreateFragmentFromMarkupPolicy(
    document: &InteractionDocument,
    markup: &[u16],
    start: usize,
    end: usize,
    base_url: &str,
    policy: html_parser::parser::parser_content_policy::ParserContentPolicy,
) -> Result<RetainedFragment, FragmentError> {
    let mut owner = document.borrow_mut();
    let native = owner.GetDocumentMut();
    if !native.IsActive() {
        return Err(FragmentError::DocumentChanged);
    }
    let identity = native.RootHandle().Identity();
    let root = html_parser::markup_fragment::CreateFragmentFromMarkupWithContext(
        native, markup, start, end, base_url, policy, false,
    )
    .map_err(|_| FragmentError::InvalidOffsets)?
    .ok_or(FragmentError::ParseFailed)?;
    Ok(RetainedFragment {
        root: native.Node(root).Id(),
        document: document.clone(),
        identity,
    })
}

use crate::core::editing::serializers::{
    markup_accumulator::{self, MarkupDocument},
    markup_formatter::ResolveUrls,
};
/// Canonical HTML/XML node serialization used by link/image drag DataTransfer.
pub fn CreateMarkup(
    document: &InteractionDocument,
    node: u64,
    resolve: ResolveUrls,
) -> Result<Vec<u16>, FragmentError> {
    let owner = document.borrow();
    let document = owner.GetDocument();
    let node = document
        .FindNodeById(node)
        .ok_or(FragmentError::InvalidSelection)?;
    Ok(markup_accumulator::CreateMarkup(
        &MarkupDocument(document),
        node,
        false,
        resolve,
    ))
}

/// A call-scoped Style engine leaf. The retained result shares the compiled
/// declaration owner; Interaction neither reparses style text nor owns a resolver.
// Kept: FrameSelection::SelectedHtmlForClipboard borrows the document’s editing style through browser::markup_sanitization::MarkupStyles.
pub trait MarkupStyleQueries {
    fn Query(
        &self,
        operation: cssom::editing_style::SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError>;
}

/// A synchronous walk over one live or staging document. The host holds the
/// layout lease and the style query for the duration of the walk. Only the
/// completed UTF-16 markup leaves the borrow.
pub type MarkupWriter<'a, E> = dyn Fn(
    &dom::Document,
    layout::result::LayoutOutput<'_>,
    &dyn MarkupStyleQueries,
) -> Result<Vec<u16>, E> + 'a;

pub use crate::core::editing::editing_position_context::{
    SerializeMarkupBody, SerializeMarkupRange, SerializeMarkupRangeWithAncestor,
};

/// FrameSelection::SelectedHtmlForClipboard's exact CreateMarkup options.
pub fn SelectedHtmlForClipboard(
    document: &dom::Document,
    layout: layout::result::LayoutOutput<'_>,
    styles: &dyn MarkupStyleQueries,
    selection: layout::values::DOMSelection,
) -> Result<
    Vec<u16>,
    crate::core::editing::serializers::styled_markup_serializer::SerializationError,
> {
    use crate::core::editing::serializers::styled_markup_accumulator::CreateMarkupOptions;
    SerializeMarkupRange(
        document,
        layout,
        styles,
        selection,
        CreateMarkupOptions {
            annotate_for_interchange: true,
            resolve_urls: ResolveUrls::NonLocal,
            ignore_css_text_transforms: true,
            skip_unselectable_content: true,
            ..Default::default()
        },
    )
}
