#![allow(non_snake_case)]

use std::rc::Rc;

use crate::error::{DOMException, DOMExceptionKind};
use crate::persistent_document::{
    DOMAttribute, DOMDocumentType, DOMNamespace, DOMNodeType, DOMShadowRootMode,
    DOMSlotAssignmentMode, PersistentDocument,
};

/// Existing DOM exception categories exposed through the mutation facade.
pub type DOMMutationError = DOMException;

// cpp: dom/dom_mutation.h:15-35
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DOMMutationType {
    kParseDocument,
    kCreateDocument,
    kCreateElement,
    kCreateText,
    kCreateComment,
    kCreateFragment,
    kAppendTextOrBr,
    kAttachShadowRoot,
    kSetShadowReferenceTarget,
    kCloneNode,
    kImportNode,
    kAppendChild,
    kInsertBefore,
    kRemoveChild,
    #[default]
    kSetAttribute,
    kRemoveAttribute,
    kRemoveAllAttributes,
    kSetTextContent,
    kSetInnerHTML,
    kSetControlChecked,
    kSetControlValue,
    kSetInputFiles,
    kSetControlIndeterminate,
    kSetDialogModal,
    kSetPopoverOpen,
    kRequestFullscreen,
    kExitFullscreen,
    kAssignSlotNodes,
    kSetOptionSelected,
    /// CSSOM mutation scope completed without a changed declaration. Retain
    /// custom-element notification, without attribute/observer/style mutation.
    kNotifyInlineStyleUnchanged,
    /// TextControlElement::SetInnerEditorValue, for programmatic view updates.
    kSetTextControlInnerEditorValue,
    /// Editable-content notification after commands mutate the resident editor.
    kSyncTextControlValueFromInnerEditor,
    kReplaceCharacterData,
    kDeleteRangeContents,
    kInsertRangeNode,
    /// Source HTMLFormControlElementWithState user-interaction flag.
    kSetControlUserEdited,
    /// Source HTMLFormControlElement's canonical autofill state.
    kSetControlAutofillState,
    /// Source SetNonDirtyValue commits value and dirtyness atomically.
    kSetNonDirtyControlValue,
    kSetControlCheckednessDirty,
    kSetControlNeedsValidityCheck,
    kResetOutput,
    /// HTMLOptionElement source state update without IDL selection-change behavior.
    kSetOptionSelectedState,
    kSetOptionDirty,
    kUpdateOptionMutationObserver,
    kSetSelectLastOnChangeOption,
    kUpdateSelectSelectedcontents,
    /// HTMLSelectElement::SelectOption(option, kDeselectOtherOptionsFlag |
    /// kMakeOptionDirtyFlag), the IDL setSelectedIndex: `child_node_id` is
    /// the option, 0 for none (html_select_element.cc:887-889).
    kSelectOption,
    /// ContainerNode::ReplaceChild (container_node.cc): `target_node_id` is
    /// the parent, `child_node_id` the new node, `before_node_id` the child
    /// it replaces.
    kReplaceChild,
    /// Element::setOuterHTML (element.cc): `target_node_id` is the element,
    /// `value` the markup parsed with its parent as context; the parsed nodes
    /// replace the element. Needs the Page HTML fragment parser.
    kSetOuterHTML,
    /// The ParentNode prepend / append / replaceChildren and ChildNode
    /// before / after / replaceWith algorithms (node.cc,
    /// container_node.cc): `target_node_id` is the parent, `nodes` the
    /// converted (Node or DOMString) arguments, `insertion` the method,
    /// `child_node_id` the ChildNode receiver and `source_node_id` the
    /// document that creates the Text nodes (Node::ConvertNodeUnionsIntoNode).
    kInsertNodes,
    /// Node::normalize (node.cc): `target_node_id` is the node.
    kNormalize,
    /// DOMImplementation::createDocumentType (dom_implementation.cc): the
    /// document `target_node_id` allocates DocumentType `child_node_id`
    /// with name `name`, publicId `value` and systemId `namespace_uri`.
    kCreateDocumentType,
    /// DOMImplementation::createDocument (dom_implementation.cc): a new
    /// XMLDocument `child_node_id` (SVG / XHTML / XML by `namespace_uri`),
    /// then DocumentType `source_node_id` (0: none) and the element
    /// `qualified_name` in `namespace_uri` (None: none) appended to it.
    kCreateXMLDocument,
    /// HTMLDialogElement::setReturnValue (html_dialog_element.h): the
    /// dialog `target_node_id`'s return_value_ becomes `utf16_value`.
    kSetDialogReturnValue,
    /// Text::splitText (text.cc:118-163): `target_node_id` is the Text node,
    /// `offset` the UTF-16 split offset and `child_node_id` the new Text
    /// node's id (the document's next node id), inserted after the target
    /// when it has a parent.
    kSplitText,
    /// Element::InsertAdjacentHTMLInternal (Chromium core/dom/element.cc:
    /// 10016-10066 at 6c1d401f): `target_node_id` is the element,
    /// `source_node_id` the context element the markup `value` is parsed
    /// with (ContextNodeForInsertion, element.cc:9970-9994, resolved by the
    /// binding), and `insertion` the position (Before: beforebegin, Prepend:
    /// afterbegin, Append: beforeend, After: afterend); the parsed fragment
    /// is inserted by Element::InsertAdjacent (element.cc:9817-9853). Needs
    /// the Page HTML fragment parser.
    kInsertAdjacentHTML,
    /// DOMParser::ParseFromStringWithoutTrustedTypes (Chromium core/xml/
    /// dom_parser.cc:34-61 at 6c1d401f): the document `target_node_id`
    /// allocates Document `child_node_id` of the SupportedType `name`
    /// (DocumentInit::WithTypeFrom: an HTMLDocument for text/html, an
    /// XMLDocument otherwise), parses `value` into it (Document::
    /// SetContentFromDOMParser -> SetContent) and sets its MIME type
    /// (Document::SetMimeType). Needs the Page HTML / XML parser service.
    kParseFromString,
    /// Document::adoptNode (Chromium core/dom/document.cc:1784-1840 at
    /// 6c1d401f): the Document `target_node_id` adopts node
    /// `child_node_id` of the same arena: its parent's RemoveChild (with the
    /// focus step), then AdoptIfNeeded (TreeScopeAdopter, here
    /// `PersistentDocument::AdoptNode`).
    ///
    /// With an `import_source` the node is `source_node_id` of another
    /// Document arena, already without a parent (its own Document ran the
    /// RemoveChild): TreeScopeAdopter::MoveTreeToNewScope /
    /// MoveNodeToNewDocument (tree_scope_adopter.cc:53-354) move it into
    /// this arena as the subtree rooted at `child_node_id`, the Document's
    /// next node id (`PersistentDocument::AdoptNodeFromDocument`).
    kAdoptNode,
}

/// The DOMParser SupportedType values (dom_parser.idl SupportedType).
pub const DOM_PARSER_SUPPORTED_TYPES: [&str; 5] = [
    "text/html",
    "text/xml",
    "application/xml",
    "application/xhtml+xml",
    "image/svg+xml",
];

/// One argument of the ParentNode / ChildNode insertion methods after its
/// IDL conversion: a node (by id) or a string that becomes a Text node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DOMNodeOrString {
    Node(u64),
    String(Rc<[u16]>),
}

/// The ParentNode / ChildNode method a `kInsertNodes` mutation runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DOMNodeInsertion {
    #[default]
    Append,
    Prepend,
    ReplaceChildren,
    Before,
    After,
    ReplaceWith,
}

#[derive(Clone)]
pub struct DOMFileListValue(pub Rc<fileapi::FileList>);
impl PartialEq for DOMFileListValue {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for DOMFileListValue {}
impl std::fmt::Debug for DOMFileListValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("FileList")
            .field(&self.0.length())
            .finish()
    }
}

/// The Document arena of a `kImportNode` original that belongs to another
/// Document (Blink Document::importNode of a Node* whose GetDocument() is a
/// same-origin frame's Document: one heap, so the original is read in place).
/// The import borrows that arena read-only while it clones into the target
/// Document; `source_node_id` names the original in it.
///
/// A `kAdoptNode` carries it too when the adopted node belongs to another
/// Document arena (Document::adoptNode / ContainerNode::InsertBefore's
/// AdoptIfNeeded of a same-origin frame's node): the node, already removed
/// from its parent by its own Document's `kRemoveChild`, moves into the
/// target Document (`PersistentDocument::AdoptNodeFromDocument`).
#[derive(Clone)]
pub struct DOMImportSource(pub Rc<std::cell::RefCell<crate::persistent_document::DOM>>);
impl PartialEq for DOMImportSource {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for DOMImportSource {}
impl std::fmt::Debug for DOMImportSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DOMImportSource")
    }
}

// cpp: dom/dom_mutation.h:40-51
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DOMMutation {
    pub mutation_type: DOMMutationType,
    pub target_node_id: u64,
    pub name: String,
    /// Canonical qualified name for source element/attribute edit commands. Scalar
    /// name fields remain notification metadata only when this is present.
    pub qualified_name: Option<foundation::QualifiedName>,
    /// Namespace prefix retained separately from the local name.  Ordinary
    /// HTML attributes leave this empty; namespace-aware DOM entry points
    /// populate it from the qualified name.
    pub prefix: String,
    pub value: String,
    pub file_list: Option<DOMFileListValue>,
    /// Exact JavaScript/WTF-16 value. None uses the UTF-8 convenience field.
    pub utf16_value: Option<std::rc::Rc<[u16]>>,
    /// ElementCreationOptions.is (one-shot ElementRareData, not an attribute).
    pub is_value: Option<std::rc::Rc<[u16]>>,
    pub namespace_uri: String,
    pub bool_value: bool,
    /// Source SetSelectedState skip_mutation_observer parameter.
    pub option_skip_mutation_observer: bool,
    /// Typed source autofill state for kSetControlAutofillState.
    pub autofill_state: crate::DOMAutofillState,
    /// CSSOM's existing-declaration mutation classification for a null-namespace
    /// style attribute. Generic setAttribute/cssText writes leave this false.
    pub inline_style_independent: bool,
    /// Parsed declaration ownership travels with a CSSOM style write, before
    /// mutation callbacks can reenter the document. Concrete types stay private.
    pub inline_style: Option<cssom::CSSInlineStyle>,
    /// ShadowRoot::referenceTarget nullable DOMString (also attachShadow init).
    pub reference_target: Option<String>,
    pub child_node_id: u64,
    /// Source node for an import into target_node_id (the destination document).
    /// For kSetAttribute, a nonzero id is the element Element::
    /// SetElementAttribute records as the attribute's explicitly set element
    /// (the content attribute becomes the empty string).
    pub source_node_id: u64,
    /// A `kImportNode` whose original is a node of another Document arena:
    /// `source_node_id` is resolved there, not in the target's arena.
    pub import_source: Option<DOMImportSource>,
    pub before_node_id: u64,
    /// Ordered source identities for atomic HTMLSlotElement.assign(). For
    /// kSetAttribute, a non-empty list is the explicitly set attr-elements of
    /// Element::SetElementArrayAttribute (the content attribute becomes the
    /// empty string).
    pub node_ids: Vec<u64>,
    /// CharacterData::replaceData offsets/counts use UTF-16 code units.
    pub offset: usize,
    pub count: usize,
    /// A live DOM-owned range, never a browser-owned endpoint map.
    pub range: Option<crate::range::DOMRangeHandle>,
    /// The converted arguments of a `kInsertNodes` mutation.
    pub nodes: Vec<DOMNodeOrString>,
    /// The method of a `kInsertNodes` mutation.
    pub insertion: DOMNodeInsertion,
}

impl DOMMutation {
    /// DOMParser and static SVG resources both build a detached document
    /// in this arena. Reserve the next ID without allocating a node.
    pub fn ParseFromString(
        document: &PersistentDocument,
        mime_type: &str,
        value: String,
        utf16_value: Option<Rc<[u16]>>,
    ) -> Self {
        Self {
            mutation_type: DOMMutationType::kParseFromString,
            target_node_id: document.RootHandle().Id(),
            child_node_id: document.NextNodeId(),
            name: mime_type.to_owned(),
            value,
            utf16_value,
            ..Default::default()
        }
    }

    /// DocumentInit::ComputeDocumentType for DOMParser's supported MIME types.
    pub fn ParsedDocumentType(&self) -> DOMDocumentType {
        match self.name.as_str() {
            "text/html" => DOMDocumentType::kHTML,
            "image/svg+xml" => DOMDocumentType::kSVG,
            _ => DOMDocumentType::kXML,
        }
    }

    /// Resolve a parser's handle only in the caller's live arena. The markup
    /// engine checks its children before Range normalization. DOM repeats the
    /// check at commit because the embedding may replace that entire engine.
    pub fn ParsedNodeIndex(
        &self,
        document: &PersistentDocument,
        parsed: crate::Node,
    ) -> Result<usize, DOMMutationError> {
        let index = parsed.Index(document);
        if self.mutation_type == DOMMutationType::kParseFromString {
            // DOMParser::ParseFromStringWithoutTrustedTypes (dom_parser.cc:34-61).
            return index
                .filter(|&i| {
                    parsed.Id() == self.child_node_id
                        && i != document.Root()
                        && document.Node(i).Type() == DOMNodeType::kDocument
                        && document.DocumentType(i) == self.ParsedDocumentType()
                        && document.ContentTypeStr(i) == self.name
                })
                .ok_or(DOMException {
                    kind: DOMExceptionKind::LogicError,
                    message: "invalid DOMParser document",
                });
        }
        index
            .filter(|&i| {
                document.Node(i).Type() == DOMNodeType::kDocumentFragment
                    && document.Node(i).Parent().is_none()
                    && document.ShadowHost(i).is_none()
                    && document
                        .FindNodeById(self.target_node_id)
                        .is_some_and(|target| {
                            target != i && document.TemplateContents(target) != Some(i)
                        })
            })
            .ok_or(DOMException {
                kind: DOMExceptionKind::LogicError,
                message: "invalid parser fragment",
            })
    }
}

// cpp: dom/dom_mutation.h:53-54
pub type DOMMutationList = Vec<DOMMutation>;
pub type DOMMutationEmitter = Box<dyn FnMut(&DOMMutation)>;

// cpp: dom/dom_mutation.cc:12-86
pub(crate) fn ValidateDOMMutation(
    document: &PersistentDocument,
    mutation: &DOMMutation,
    allow_fragment_parser: bool,
) -> Result<(), DOMMutationError> {
    if mutation.mutation_type == DOMMutationType::kParseDocument {
        return Err(DOMException {
            kind: DOMExceptionKind::InvalidArgument,
            message: "parse-document mutation must be applied through Page",
        });
    }
    let Some(target) = document.FindNodeById(mutation.target_node_id) else {
        return Err(DOMException {
            kind: DOMExceptionKind::InvalidArgument,
            message: "DOM mutation target does not exist",
        });
    };
    match mutation.mutation_type {
        DOMMutationType::kCreateDocument
        | DOMMutationType::kCreateElement
        | DOMMutationType::kCreateText
        | DOMMutationType::kCreateComment
        | DOMMutationType::kCreateFragment
        | DOMMutationType::kCreateDocumentType => {
            if document.Node(target).Type() != DOMNodeType::kDocument
                || mutation.child_node_id != document.NextNodeId()
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "invalid node allocation mutation",
                });
            }
        }
        DOMMutationType::kParseFromString => {
            if document.Node(target).Type() != DOMNodeType::kDocument
                || mutation.child_node_id != document.NextNodeId()
                || !DOM_PARSER_SUPPORTED_TYPES.contains(&mutation.name.as_str())
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "invalid DOMParser document mutation",
                });
            }
            if !allow_fragment_parser {
                return Err(DOMException {
                    kind: DOMExceptionKind::LogicError,
                    message: "parseFromString mutation requires the Page document parser service",
                });
            }
        }
        DOMMutationType::kCreateXMLDocument => {
            if document.Node(target).Type() != DOMNodeType::kDocument
                || mutation.child_node_id != document.NextNodeId()
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "invalid node allocation mutation",
                });
            }
            // The binding passes a DocumentType without a parent (a parented
            // doctype would be moved by Blink's AppendChild).
            if mutation.source_node_id != 0
                && document.FindNodeById(mutation.source_node_id).is_none_or(|doctype| {
                    document.Node(doctype).Type() != DOMNodeType::kDocumentType
                        || document.Node(doctype).Parent().is_some()
                })
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "invalid document type for createDocument",
                });
            }
        }
        DOMMutationType::kSetShadowReferenceTarget => {
            if document.ShadowHost(target).is_none() {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "referenceTarget requires a ShadowRoot",
                });
            }
        }
        DOMMutationType::kAttachShadowRoot => {
            // element.cc:7795-7812: a declarative root is reused (emptied)
            // by attachShadow; the mutation then names that root.
            let expected_root_id = match document.ShadowRoot(target) {
                Some(root) if document.IsDeclarativeShadowRoot(root) => document.Node(root).Id(),
                Some(_) => 0,
                None => document.NextNodeId(),
            };
            if document.Node(target).Type() != DOMNodeType::kElement
                || expected_root_id == 0
                || mutation.child_node_id != expected_root_id
                || !matches!(mutation.value.as_str(), "open" | "closed")
                || !matches!(mutation.name.as_str(), "named" | "manual")
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "invalid shadow root attachment",
                });
            }
        }
        DOMMutationType::kAssignSlotNodes => {
            if !document.Node(target).IsHTMLElement("slot")
                || mutation.node_ids.iter().any(|&id| {
                    document.FindNodeById(id).is_none_or(|node| {
                        !matches!(
                            document.Node(node).Type(),
                            DOMNodeType::kElement | DOMNodeType::kText
                        )
                    })
                })
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "invalid manual slot assignment",
                });
            }
        }
        DOMMutationType::kImportNode => {
            // The original is read in its own Document: this arena, or the
            // other arena an import of another Document's node lends.
            let original_is_importable = |original: &PersistentDocument| {
                original
                    .FindNodeById(mutation.source_node_id)
                    .is_some_and(|source| {
                        original.Node(source).Type() != DOMNodeType::kDocument
                            && original.ShadowHost(source).is_none()
                    })
            };
            let importable = match &mutation.import_source {
                None => original_is_importable(document),
                Some(source) => source.0.try_borrow().is_ok_and(|original| {
                    original.GetDocument().ArenaId() != document.ArenaId()
                        && original_is_importable(original.GetDocument())
                }),
            };
            if document.Node(target).Type() != DOMNodeType::kDocument
                || mutation.child_node_id != document.NextNodeId()
                || !importable
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "invalid node import mutation",
                });
            }
        }
        DOMMutationType::kCloneNode => {
            if mutation.child_node_id != document.NextNodeId()
                || document.Node(target).Type() == DOMNodeType::kDocument
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "invalid node clone mutation",
                });
            }
        }
        DOMMutationType::kAppendChild
        | DOMMutationType::kInsertBefore
        | DOMMutationType::kRemoveChild => {
            let Some(child) = document.FindNodeById(mutation.child_node_id) else {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "missing child",
                });
            };
            if mutation.mutation_type == DOMMutationType::kRemoveChild {
                if document.Node(child).Parent() != Some(target) {
                    return Err(DOMException {
                        kind: DOMExceptionKind::InvalidArgument,
                        message: "child is not in parent",
                    });
                }
            } else {
                if !matches!(
                    document.Node(target).Type(),
                    DOMNodeType::kElement | DOMNodeType::kDocument | DOMNodeType::kDocumentFragment
                ) {
                    return Err(DOMException {
                        kind: DOMExceptionKind::InvalidArgument,
                        message: "parent cannot contain children",
                    });
                }
                if document.IsShadowIncludingInclusiveAncestor(child, target) {
                    return Err(DOMException {
                        kind: DOMExceptionKind::InvalidArgument,
                        message: "insertion would create a cycle",
                    });
                }
                if mutation.mutation_type == DOMMutationType::kInsertBefore
                    && mutation.before_node_id != 0
                {
                    let before = document.FindNodeById(mutation.before_node_id);
                    if before.is_none_or(|before| document.Node(before).Parent() != Some(target)) {
                        return Err(DOMException {
                            kind: DOMExceptionKind::InvalidArgument,
                            message: "reference is not in parent",
                        });
                    }
                }
            }
        }
        DOMMutationType::kParseDocument => {}
        DOMMutationType::kSetAttribute
        | DOMMutationType::kRemoveAttribute
        | DOMMutationType::kRemoveAllAttributes
        | DOMMutationType::kNotifyInlineStyleUnchanged => {
            if document.Node(target).Type() != DOMNodeType::kElement {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "DOM attribute mutation target is not an element",
                });
            }
            if mutation.name.is_empty()
                && mutation.mutation_type != DOMMutationType::kRemoveAllAttributes
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "DOM attribute mutation name is empty",
                });
            }
            if mutation.mutation_type == DOMMutationType::kSetAttribute
                && mutation.node_ids.iter().any(|&id| {
                    document
                        .FindNodeById(id)
                        .is_none_or(|element| document.Node(element).Type() != DOMNodeType::kElement)
                })
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "reflected attribute elements must be elements",
                });
            }
            if mutation.mutation_type == DOMMutationType::kSetAttribute
                && mutation.source_node_id != 0
                && document
                    .FindNodeById(mutation.source_node_id)
                    .is_none_or(|element| document.Node(element).Type() != DOMNodeType::kElement)
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "reflected attribute element is not an element",
                });
            }
        }
        DOMMutationType::kSplitText => {
            if document.Node(target).Type() != DOMNodeType::kText
                || mutation.child_node_id != document.NextNodeId()
            {
                return Err(crate::range::DOMRangeError::InvalidNodeType.into());
            }
            if mutation.offset > document.CharacterDataUTF16(target).len() {
                return Err(crate::range::DOMRangeError::InvalidOffset.into());
            }
        }
        DOMMutationType::kReplaceCharacterData => {
            if !matches!(
                document.Node(target).Type(),
                DOMNodeType::kText | DOMNodeType::kComment | DOMNodeType::kProcessingInstruction
            ) {
                return Err(crate::range::DOMRangeError::InvalidNodeType.into());
            }
            if mutation.offset > document.Node(target).Data().encode_utf16().count() {
                return Err(crate::range::DOMRangeError::InvalidOffset.into());
            }
        }
        DOMMutationType::kDeleteRangeContents | DOMMutationType::kInsertRangeNode => {
            let range = mutation.range.as_ref().ok_or_else(|| DOMMutationError {
                kind: DOMExceptionKind::InvalidArgument,
                message: "range mutation requires a live range",
            })?;
            if document.Range(range).is_none() {
                return Err(crate::range::DOMRangeError::WrongDocument.into());
            }
            if mutation.mutation_type == DOMMutationType::kInsertRangeNode {
                document.ValidateRangeInsertion(range, mutation.child_node_id)?;
            }
        }
        DOMMutationType::kAppendTextOrBr => {
            if !matches!(
                document.Node(target).Type(),
                DOMNodeType::kElement | DOMNodeType::kDocumentFragment
            ) || mutation.utf16_value.is_none()
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "AppendTextOrBr requires a container and retained UTF-16 text",
                });
            }
        }
        DOMMutationType::kSetTextContent => {
            if !matches!(
                document.Node(target).Type(),
                DOMNodeType::kElement
                    | DOMNodeType::kDocumentFragment
                    | DOMNodeType::kText
                    | DOMNodeType::kComment
                    | DOMNodeType::kProcessingInstruction
            ) {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "DOM text mutation target cannot contain text",
                });
            }
        }
        DOMMutationType::kReplaceChild => {
            let (Some(child), Some(old)) = (
                document.FindNodeById(mutation.child_node_id),
                document.FindNodeById(mutation.before_node_id),
            ) else {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "missing child",
                });
            };
            if !matches!(
                document.Node(target).Type(),
                DOMNodeType::kElement | DOMNodeType::kDocument | DOMNodeType::kDocumentFragment
            ) || document.Node(child).Type() == DOMNodeType::kDocument
                || document.IsShadowIncludingInclusiveAncestor(child, target)
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::HierarchyRequestError,
                    message: "The new child element contains the parent.",
                });
            }
            if document.Node(old).Parent() != Some(target) {
                return Err(DOMException {
                    kind: DOMExceptionKind::NotFoundError,
                    message: "The node to be replaced is not a child of this node.",
                });
            }
        }
        DOMMutationType::kInsertNodes => {
            let missing = mutation.nodes.iter().any(|item| match item {
                DOMNodeOrString::Node(id) => document.FindNodeById(*id).is_none(),
                DOMNodeOrString::String(_) => false,
            });
            let child_missing = matches!(
                mutation.insertion,
                DOMNodeInsertion::Before | DOMNodeInsertion::After | DOMNodeInsertion::ReplaceWith
            ) && document.FindNodeById(mutation.child_node_id).is_none();
            if missing
                || child_missing
                || document
                    .FindNodeById(mutation.source_node_id)
                    .is_none_or(|owner| document.Node(owner).Type() != DOMNodeType::kDocument)
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "invalid node insertion mutation",
                });
            }
        }
        DOMMutationType::kNormalize => {}
        // document.cc:1787-1807: a Document or a ShadowRoot is not adopted
        // (the binding throws NotSupportedError / HierarchyRequestError).
        DOMMutationType::kAdoptNode => {
            let adoptable = match &mutation.import_source {
                None => document.FindNodeById(mutation.child_node_id).is_some_and(|node| {
                    document.Node(node).Type() != DOMNodeType::kDocument
                        && document.ShadowHost(node).is_none()
                }),
                // A node of another arena: its own Document already removed
                // it from its parent (document.cc:1819-1834).
                Some(source) => {
                    mutation.child_node_id == document.NextNodeId()
                        && source.0.try_borrow().is_ok_and(|original| {
                            let original = original.GetDocument();
                            original.ArenaId() != document.ArenaId()
                                && original.FindNodeById(mutation.source_node_id).is_some_and(
                                    |node| {
                                        original.Node(node).Type() != DOMNodeType::kDocument
                                            && original.ShadowHost(node).is_none()
                                            && original.Node(node).Parent().is_none()
                                    },
                                )
                        })
                }
            };
            if document.Node(target).Type() != DOMNodeType::kDocument || !adoptable {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "invalid node adoption mutation",
                });
            }
        }
        DOMMutationType::kSetOuterHTML => {
            if document.Node(target).Type() != DOMNodeType::kElement {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "outerHTML mutation target is not an element",
                });
            }
            if !allow_fragment_parser {
                return Err(DOMException {
                    kind: DOMExceptionKind::LogicError,
                    message: "outerHTML mutation requires the Page HTML parser service",
                });
            }
        }
        DOMMutationType::kInsertAdjacentHTML => {
            let context_valid = document
                .FindNodeById(mutation.source_node_id)
                .is_some_and(|context| {
                    matches!(
                        document.Node(context).Type(),
                        DOMNodeType::kElement | DOMNodeType::kDocumentFragment
                    )
                });
            if document.Node(target).Type() != DOMNodeType::kElement || !context_valid {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "insertAdjacentHTML mutation needs an element and a context",
                });
            }
            if !allow_fragment_parser {
                return Err(DOMException {
                    kind: DOMExceptionKind::LogicError,
                    message: "insertAdjacentHTML mutation requires the Page HTML parser service",
                });
            }
        }
        DOMMutationType::kSetInnerHTML => {
            if !matches!(
                document.Node(target).Type(),
                DOMNodeType::kElement | DOMNodeType::kDocumentFragment
            ) {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "innerHTML mutation target cannot contain children",
                });
            }
            if !allow_fragment_parser {
                return Err(DOMException {
                    kind: DOMExceptionKind::LogicError,
                    message: "innerHTML mutation requires the Page HTML parser service",
                });
            }
        }
        DOMMutationType::kSetControlChecked => {
            if !document.Node(target).IsHTMLElement("input") {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "checked state mutation target is not an input",
                });
            }
        }
        DOMMutationType::kSetControlIndeterminate => {
            if !document.Node(target).IsHTMLElement("input") {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "indeterminate state mutation target is not an input",
                });
            }
        }
        DOMMutationType::kSetDialogModal | DOMMutationType::kSetDialogReturnValue => {
            if !document.Node(target).IsHTMLElement("dialog") {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "modal state mutation target is not a dialog",
                });
            }
        }
        DOMMutationType::kSetPopoverOpen => {
            if document.Node(target).Type() != DOMNodeType::kElement {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "popover method requires an element receiver",
                });
            }
        }
        DOMMutationType::kRequestFullscreen => {
            if document.Node(target).Type() != DOMNodeType::kElement
                || !document.IsConnectedToDocument(target)
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "fullscreen request target is not a connected element",
                });
            }
        }
        DOMMutationType::kExitFullscreen => {
            if document.Node(target).Type() != DOMNodeType::kDocument {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "exitFullscreen target is not a document",
                });
            }
        }
        DOMMutationType::kSetSelectLastOnChangeOption
        | DOMMutationType::kUpdateSelectSelectedcontents
        | DOMMutationType::kSelectOption => {
            if !document.Node(target).IsHTMLElement("select")
                || mutation.child_node_id != 0
                    && document
                        .FindNodeById(mutation.child_node_id)
                        .is_none_or(|option| document.OptionOwnerSelect(option) != Some(target))
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "select option mutation requires its owning select",
                });
            }
        }
        DOMMutationType::kSetOptionSelected
        | DOMMutationType::kSetOptionSelectedState
        | DOMMutationType::kSetOptionDirty
        | DOMMutationType::kUpdateOptionMutationObserver => {
            if !document.Node(target).IsHTMLElement("option") {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "selected mutation target is not an option",
                });
            }
        }
        DOMMutationType::kSetTextControlInnerEditorValue
        | DOMMutationType::kSyncTextControlValueFromInnerEditor => {
            if document.TextControlInnerEditorElement(target).is_none() {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "inner editor mutation target is not a text control",
                });
            }
        }
        DOMMutationType::kSetInputFiles => {
            if !document.Node(target).IsHTMLElement("input") || mutation.file_list.is_none() {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "files mutation requires an input and FileList",
                });
            }
        }
        DOMMutationType::kSetControlCheckednessDirty => {
            if !document.Node(target).IsHTMLElement("input") {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "checkedness dirty state requires an input",
                });
            }
        }
        DOMMutationType::kResetOutput => {
            if !document.Node(target).IsHTMLElement("output") {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "output reset requires an output element",
                });
            }
        }
        DOMMutationType::kSetControlNeedsValidityCheck => {
            if document.FormControlClass(target).is_none()
                && !document.ElementInternalsTargetIsFormAssociated(target)
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "validity state requires a native listed form control",
                });
            }
        }
        DOMMutationType::kSetControlUserEdited | DOMMutationType::kSetControlAutofillState => {
            if !document.ClassSupportsFormStateRestore(target) {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "control state mutation target has no native form state",
                });
            }
        }
        DOMMutationType::kSetControlValue | DOMMutationType::kSetNonDirtyControlValue => {
            if document.InputType(target) == Some(crate::persistent_document::DOMInputType::kFile)
                && mutation
                    .utf16_value
                    .as_ref()
                    .map_or(!mutation.value.is_empty(), |value| !value.is_empty())
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "a file input value can only be cleared",
                });
            }
            if !document.Node(target).IsHTMLElement("input")
                && !document.Node(target).IsHTMLElement("textarea")
                && !document.Node(target).IsHTMLElement("select")
            {
                return Err(DOMException {
                    kind: DOMExceptionKind::InvalidArgument,
                    message: "control value mutation target is not a value control",
                });
            }
        }
    }
    Ok(())
}

// cpp: dom/dom_mutation.h:58-58
// cpp: dom/dom_mutation.cc:90-154
pub fn ApplyDOMMutations(document: &mut PersistentDocument, mutations: &[DOMMutation]) {
    TryApplyDOMMutations(document, mutations).unwrap_or_else(|error| std::panic::panic_any(error));
}

/// Fallible entry to the same validation and mutation algorithm. The legacy
/// entry above retains its C++ exception-style panic payloads.
pub fn TryApplyDOMMutations(
    document: &mut PersistentDocument,
    mutations: &[DOMMutation],
) -> Result<(), DOMMutationError> {
    for mutation in mutations {
        ValidateDOMMutation(document, mutation, false)?;
    }
    for mutation in mutations {
        let target = document
            .FindNodeById(mutation.target_node_id)
            .expect("validated DOM mutation target must exist");
        match mutation.mutation_type {
            DOMMutationType::kCreateDocument => {
                document.CreateHTMLDocument(if mutation.bool_value {
                    Some(mutation.value.clone())
                } else {
                    None
                });
            }
            // cpp: dom_implementation.cc DOMImplementation::createDocumentType
            DOMMutationType::kCreateDocumentType => {
                document.CreateDocumentType(
                    mutation.name.clone(),
                    mutation.value.clone(),
                    mutation.namespace_uri.clone(),
                );
            }
            // cpp: dom_implementation.cc DOMImplementation::createDocument
            DOMMutationType::kCreateXMLDocument => {
                const SVG: &str = "http://www.w3.org/2000/svg";
                const XHTML: &str = "http://www.w3.org/1999/xhtml";
                let kind = if mutation.namespace_uri == SVG {
                    crate::persistent_document::DOMDocumentType::kSVG
                } else {
                    crate::persistent_document::DOMDocumentType::kXML
                };
                let created = document.CreateXMLDocument(kind);
                debug_assert_eq!(document.Node(created).Id(), mutation.child_node_id);
                if mutation.source_node_id != 0 {
                    let doctype = document
                        .FindNodeById(mutation.source_node_id)
                        .expect("validated createDocument doctype");
                    document.AppendChild(created, doctype);
                    document.AdoptNode(doctype, created);
                }
                if let Some(name) = &mutation.qualified_name {
                    let namespace = match mutation.namespace_uri.as_str() {
                        SVG => DOMNamespace::kSVG,
                        "http://www.w3.org/1998/Math/MathML" => DOMNamespace::kMathML,
                        XHTML => DOMNamespace::kHTML,
                        _ => DOMNamespace::kNone,
                    };
                    let element =
                        document.CreateElementWithQualifiedName(namespace, name.clone(), Vec::new());
                    document.AppendChild(created, element);
                    document.AdoptNode(element, created);
                }
            }
            DOMMutationType::kCreateElement => {
                // bool_value distinguishes Document::createElementNS from the
                // ordinary HTML creation convenience when namespace is null.
                let namespace = match mutation.namespace_uri.as_str() {
                    "http://www.w3.org/2000/svg" => DOMNamespace::kSVG,
                    "http://www.w3.org/1998/Math/MathML" => DOMNamespace::kMathML,
                    "http://www.w3.org/1999/xhtml" => DOMNamespace::kHTML,
                    _ if mutation.bool_value => DOMNamespace::kNone,
                    _ => DOMNamespace::kHTML,
                };
                let element = if let Some(name) = &mutation.qualified_name {
                    document.CreateElementWithQualifiedName(namespace, name.clone(), Vec::new())
                } else if !mutation.bool_value
                    && mutation.prefix.is_empty()
                    && mutation.namespace_uri.is_empty()
                {
                    document.CreateElementDefault(namespace, mutation.name.clone())
                } else {
                    document.CreateElementWithQualifiedName(
                        namespace,
                        foundation::QualifiedName::new(
                            if mutation.prefix.is_empty() {
                                foundation::AtomicString::default()
                            } else {
                                foundation::AtomicString::from_str(&mutation.prefix)
                            },
                            foundation::AtomicString::from_str(&mutation.name),
                            if mutation.namespace_uri.is_empty() {
                                foundation::AtomicString::default()
                            } else {
                                foundation::AtomicString::from_str(&mutation.namespace_uri)
                            },
                        ),
                        Vec::new(),
                    )
                };
                if let Some(is_value) = mutation.is_value.as_ref() {
                    document.SetElementIsValueUTF16(element, is_value.clone());
                }
            }
            DOMMutationType::kAppendTextOrBr => {
                document.AppendTextOrBrUTF16(
                    target,
                    mutation
                        .utf16_value
                        .as_deref()
                        .expect("AppendTextOrBr retains exact source text"),
                );
            }
            DOMMutationType::kCreateText => {
                if let Some(units) = &mutation.utf16_value {
                    document.CreateTextUTF16(units);
                } else {
                    document.CreateText(mutation.value.clone());
                }
            }
            DOMMutationType::kCreateComment => {
                if let Some(units) = &mutation.utf16_value {
                    document.CreateCommentUTF16(units);
                } else {
                    document.CreateComment(mutation.value.clone());
                }
            }
            DOMMutationType::kCreateFragment => {
                document.CreateDocumentFragment();
            }
            DOMMutationType::kAttachShadowRoot => {
                let mode = if mutation.value == "open" {
                    DOMShadowRootMode::kOpen
                } else {
                    DOMShadowRootMode::kClosed
                };
                let slot_assignment = if mutation.name == "named" {
                    DOMSlotAssignmentMode::kNamed
                } else {
                    DOMSlotAssignmentMode::kManual
                };
                // Element::attachShadow (element.cc:7795-7821): an existing
                // declarative root is emptied and reused; the returned root
                // is never declarative afterwards.
                let root = match document.ShadowRoot(target) {
                    Some(_) => document.AttachShadowRootInternal(
                        target,
                        mode,
                        mutation.bool_value,
                        slot_assignment,
                        false,
                        false,
                        None,
                    ),
                    None => {
                        let root = document
                            .AttachShadowRootWithSlotAssignment(target, mode, slot_assignment);
                        document.SetShadowRootDelegatesFocus(root, mutation.bool_value);
                        document
                            .SetShadowReferenceTarget(root, mutation.reference_target.clone());
                        root
                    }
                };
                document.SetIsDeclarativeShadowRoot(root, false);
                debug_assert_eq!(document.Node(root).Id(), mutation.child_node_id);
            }
            DOMMutationType::kSetShadowReferenceTarget => {
                document.SetShadowReferenceTarget(target, mutation.reference_target.clone());
            }
            DOMMutationType::kAssignSlotNodes => {
                let nodes = mutation
                    .node_ids
                    .iter()
                    .map(|&id| {
                        document
                            .FindNodeById(id)
                            .expect("validated assigned node must exist")
                    })
                    .collect();
                document.AssignSlotNodes(target, nodes);
            }
            DOMMutationType::kCloneNode => {
                document.CloneNode(target, mutation.bool_value);
            }
            DOMMutationType::kImportNode => match &mutation.import_source {
                None => {
                    let source = document
                        .FindNodeById(mutation.source_node_id)
                        .expect("validated import source must exist");
                    document.ImportNode(source, target, mutation.bool_value);
                }
                Some(source) => {
                    let original = source.0.borrow();
                    let original = original.GetDocument();
                    let source = original
                        .FindNodeById(mutation.source_node_id)
                        .expect("validated import source must exist");
                    document.ImportNodeFromDocument(original, source, target, mutation.bool_value);
                }
            },
            DOMMutationType::kAppendChild | DOMMutationType::kInsertBefore => {
                let child = document
                    .FindNodeById(mutation.child_node_id)
                    .expect("validated DOM mutation child must exist");
                let before = document.FindNodeById(mutation.before_node_id);
                let children = if document.Node(child).Type() == DOMNodeType::kDocumentFragment {
                    document.Node(child).Children().to_vec()
                } else {
                    vec![child]
                };
                for item in children {
                    if Some(item) == before {
                        continue;
                    }
                    if let Some(before) = before {
                        document.InsertBefore(target, item, before);
                    } else {
                        document.AppendChild(target, item);
                    }
                }
            }
            DOMMutationType::kRemoveChild => {
                let child = document
                    .FindNodeById(mutation.child_node_id)
                    .expect("validated DOM mutation child must exist");
                document.Remove(child);
            }
            DOMMutationType::kParseDocument => {}
            DOMMutationType::kSetAttribute
                if mutation.qualified_name.is_none()
                    && mutation.name == "style"
                    && mutation.namespace_uri.is_empty()
                    && mutation.inline_style.is_some() =>
            {
                // InlineCSSStyleDeclaration::DidMutate: the declaration owner
                // changed; the attribute is its synchronized projection.
                document.InlineStyleChanged(
                    target,
                    mutation.inline_style.clone().expect("checked above"),
                    mutation.inline_style_independent,
                );
            }
            DOMMutationType::kSetAttribute if mutation.source_node_id != 0 => {
                // cpp: third_party/blink/renderer/core/dom/element.cc
                // Element::SetElementAttribute (an element-reflecting IDL
                // setter such as popoverTargetElement): setAttribute(name,
                // g_empty_atom), then the explicitly set element.
                let element = document
                    .FindNodeById(mutation.source_node_id)
                    .expect("validated reflected attribute element must exist");
                document.SetElementAttribute(target, &mutation.name, Some(element));
            }
            DOMMutationType::kSetAttribute if !mutation.node_ids.is_empty() => {
                // Element::SetElementArrayAttribute (element.cc:1651-1706, a
                // FrozenArray<Element>? reflecting IDL setter such as
                // ariaLabelledByElements): setAttribute(name, g_empty_atom),
                // then the explicitly set attr-elements. An empty list is
                // the plain empty-string attribute (GetExplicitlySetElementsForAttr
                // treats an empty set as none).
                let elements: Vec<usize> = mutation
                    .node_ids
                    .iter()
                    .map(|&id| {
                        document
                            .FindNodeById(id)
                            .expect("validated reflected attribute elements must exist")
                    })
                    .collect();
                document.SetElementArrayAttribute(target, &mutation.name, &elements);
            }
            DOMMutationType::kSetAttribute => {
                let attribute = DOMAttribute {
                    prefix: mutation.prefix.clone(),
                    local_name: mutation.name.clone(),
                    namespace_uri: mutation.namespace_uri.clone(),
                    value: mutation.value.clone(),
                    ..DOMAttribute::default()
                };
                if let Some(name) = &mutation.qualified_name {
                    document.SetAttributeByQualifiedNameUTF16(
                        target,
                        name,
                        mutation
                            .utf16_value
                            .clone()
                            .expect("qualified attribute write retains UTF-16 value"),
                        mutation.inline_style_independent,
                    );
                } else if let Some(units) = mutation.utf16_value.as_deref().or_else(|| {
                    mutation
                        .inline_style
                        .as_ref()
                        .map(|style| style.SourceTextUTF16())
                }) {
                    // The typed CSSOM source owns exact UTF-16 text. Its legacy
                    // UTF-8 projection must not replace that value or discard
                    // the independent-property invalidation classification.
                    document.SetAttributeUTF16WithInlineStyleChange(
                        target,
                        attribute,
                        units,
                        mutation.inline_style_independent,
                    );
                } else {
                    document.SetAttributeWithInlineStyleChange(
                        target,
                        attribute,
                        mutation.inline_style_independent,
                    );
                }
                if mutation.name == "style" && mutation.namespace_uri.is_empty() {
                    if let Some(style) = &mutation.inline_style {
                        document.Node(target).RetainInlineStyle(style.clone());
                    }
                }
            }
            DOMMutationType::kRemoveAttribute => {
                if let Some(name) = &mutation.qualified_name {
                    document.RemoveAttributeByQualifiedName(target, name);
                } else {
                    document.RemoveAttribute(target, &mutation.name, &mutation.namespace_uri);
                }
            }
            DOMMutationType::kRemoveAllAttributes => document.RemoveAllAttributesForCloning(target),
            DOMMutationType::kNotifyInlineStyleUnchanged => {
                // cpp: StyleAttributeMutationScope destructor notifies a custom
                // element even when SetPropertyInternal returns kNoChanges.
                let value = document
                    .Node(target)
                    .FindAttribute("style")
                    .map(|a| a.value.clone());
                document.CustomElementAttributeWillChange(
                    target,
                    "style",
                    "",
                    value.clone(),
                    value,
                );
            }
            DOMMutationType::kReplaceCharacterData => {
                if let Some(units) = &mutation.utf16_value {
                    document.ReplaceDataUTF16(target, mutation.offset, mutation.count, units)?;
                } else {
                    document.ReplaceData(
                        target,
                        mutation.offset,
                        mutation.count,
                        &mutation.value,
                    )?;
                }
            }
            DOMMutationType::kSplitText => {
                let next = document.SplitText(target, mutation.offset)?;
                debug_assert_eq!(document.Node(next).Id(), mutation.child_node_id);
            }
            DOMMutationType::kDeleteRangeContents => {
                document.DeleteRangeContents(
                    mutation.range.as_ref().expect("validated range mutation"),
                )?;
            }
            DOMMutationType::kInsertRangeNode => {
                document.InsertRangeNode(
                    mutation.range.as_ref().expect("validated range mutation"),
                    mutation.child_node_id,
                )?;
            }
            DOMMutationType::kSetTextContent => {
                if let Some(units) = &mutation.utf16_value {
                    document.SetTextContentUTF16(target, units);
                } else {
                    document.SetTextContent(target, mutation.value.clone());
                }
            }
            DOMMutationType::kSetInnerHTML
            | DOMMutationType::kSetOuterHTML
            | DOMMutationType::kInsertAdjacentHTML
            | DOMMutationType::kParseFromString => {}
            DOMMutationType::kReplaceChild => {
                crate::tree_mutation::ReplaceChild(document, target, mutation)?;
            }
            DOMMutationType::kInsertNodes => {
                crate::tree_mutation::InsertNodes(document, target, mutation)?;
            }
            DOMMutationType::kNormalize => {
                crate::tree_mutation::Normalize(document, target)?;
            }
            // cpp: document.cc:1819-1837 Document::adoptNode: the parent's
            // RemoveChild, then AdoptIfNeeded.
            DOMMutationType::kAdoptNode => match &mutation.import_source {
                None => {
                    let source = document
                        .FindNodeById(mutation.child_node_id)
                        .expect("validated adopted node must exist");
                    document.Remove(source);
                    document.AdoptNode(source, target);
                }
                Some(source) => {
                    let original = source.0.borrow();
                    let original = original.GetDocument();
                    let source = original
                        .FindNodeById(mutation.source_node_id)
                        .expect("validated adopted node must exist");
                    let adopted = document.AdoptNodeFromDocument(original, source, target);
                    debug_assert_eq!(document.Node(adopted).Id(), mutation.child_node_id);
                }
            },
            DOMMutationType::kSetControlChecked => {
                document.SetControlChecked(target, mutation.bool_value);
            }
            DOMMutationType::kSetControlIndeterminate => {
                document.SetControlIndeterminate(target, mutation.bool_value);
            }
            DOMMutationType::kSetDialogModal | DOMMutationType::kSetPopoverOpen => {
                return Err(DOMException {
                    kind: DOMExceptionKind::LogicError,
                    message: "popup methods require the shared native lifecycle transaction",
                });
            }
            DOMMutationType::kSetDialogReturnValue => {
                let id = document.Node(target).Id();
                let value = mutation.utf16_value.as_deref().map_or_else(
                    || mutation.value.encode_utf16().collect::<Vec<_>>(),
                    <[u16]>::to_vec,
                );
                document
                    .PopupLifecycleStateMut()
                    .dialogs
                    .entry(id)
                    .or_default()
                    .return_value = value;
            }
            DOMMutationType::kRequestFullscreen => {
                document.RequestFullscreen(target);
            }
            DOMMutationType::kExitFullscreen => {
                document.ExitFullscreen();
            }
            DOMMutationType::kSetSelectLastOnChangeOption => {
                let option = (mutation.child_node_id != 0)
                    .then(|| document.FindNodeById(mutation.child_node_id))
                    .flatten();
                document.SetSelectLastOnChangeOption(target, option);
            }
            DOMMutationType::kUpdateSelectSelectedcontents => {
                let option = (mutation.child_node_id != 0)
                    .then(|| document.FindNodeById(mutation.child_node_id))
                    .flatten();
                if mutation.bool_value {
                    document.SelectUpdateAllSelectedcontentsMultiple(target);
                } else {
                    document.SelectUpdateAllSelectedcontentsSingle(target, option);
                }
            }
            DOMMutationType::kSelectOption => {
                let option = (mutation.child_node_id != 0)
                    .then(|| document.FindNodeById(mutation.child_node_id))
                    .flatten();
                document.SelectOptionForBinding(target, option);
            }
            DOMMutationType::kSetOptionSelectedState => {
                document.SetOptionSelectedStateWithObserverUpdate(
                    target,
                    mutation.bool_value,
                    mutation.option_skip_mutation_observer,
                );
            }
            DOMMutationType::kUpdateOptionMutationObserver => {
                document.UpdateOptionMutationObserver(target, mutation.bool_value);
            }
            DOMMutationType::kSetOptionDirty => {
                document.SetOptionDirty(target, mutation.bool_value);
            }
            DOMMutationType::kSetOptionSelected => {
                document.SetOptionSelected(target, mutation.bool_value);
            }
            DOMMutationType::kSetInputFiles => {
                document.AssignInputFiles(
                    target,
                    mutation
                        .file_list
                        .as_ref()
                        .expect("validated FileList mutation")
                        .0
                        .clone(),
                );
            }
            DOMMutationType::kSetControlCheckednessDirty => {
                if mutation.bool_value {
                    document.SetControlCheckednessDirty(target);
                } else {
                    document.ClearControlCheckednessDirty(target);
                }
            }
            DOMMutationType::kSetControlNeedsValidityCheck => {
                document.SetControlNeedsValidityCheck(target);
            }
            DOMMutationType::kResetOutput => {
                document.ResetOutput(target);
            }
            DOMMutationType::kSetNonDirtyControlValue => {
                if let Some(units) = &mutation.utf16_value {
                    document.SetControlValueUTF16(target, units);
                } else {
                    document.SetControlValue(target, mutation.value.clone());
                }
                document.SetControlValueDirty(target, false);
            }
            DOMMutationType::kSetControlUserEdited => {
                document.TextControlSetUserEdited(target, mutation.bool_value);
            }
            DOMMutationType::kSetControlAutofillState => {
                document.SetAutofillState(target, mutation.autofill_state);
            }
            DOMMutationType::kSetControlValue => {
                if let Some(units) = &mutation.utf16_value {
                    document.SetControlValueUTF16(target, units);
                } else {
                    document.SetControlValue(target, mutation.value.clone());
                }
            }
            DOMMutationType::kSetTextControlInnerEditorValue => {
                if let Some(units) = &mutation.utf16_value {
                    document.SetTextControlInnerEditorValueUTF16(target, units);
                } else {
                    document.SetTextControlInnerEditorValue(target, mutation.value.clone());
                }
            }
            DOMMutationType::kSyncTextControlValueFromInnerEditor => {
                document.SyncTextControlValueFromInnerEditor(target);
            }
        }
        if matches!(
            mutation.mutation_type,
            DOMMutationType::kCreateElement
                | DOMMutationType::kCreateText
                | DOMMutationType::kCreateComment
                | DOMMutationType::kCreateFragment
                | DOMMutationType::kCreateDocumentType
        ) {
            let child = document
                .FindNodeById(mutation.child_node_id)
                .expect("new DOM node must have the declared ID");
            document.AdoptNode(child, target);
        }
    }
    Ok(())
}

// cpp: dom/dom_mutation.h:60-60
// cpp: dom/dom_mutation.cc:156-176
pub fn DOMMutationTypeName(mutation_type: DOMMutationType) -> &'static str {
    match mutation_type {
        DOMMutationType::kParseDocument => "parse-document",
        DOMMutationType::kCreateDocument => "create-document",
        DOMMutationType::kCreateElement => "create-element",
        DOMMutationType::kCreateText => "create-text",
        DOMMutationType::kCreateComment => "create-comment",
        DOMMutationType::kCreateFragment => "create-fragment",
        DOMMutationType::kAppendTextOrBr => "append-text-or-br",
        DOMMutationType::kAttachShadowRoot => "attach-shadow-root",
        DOMMutationType::kSetShadowReferenceTarget => "set-shadow-reference-target",
        DOMMutationType::kCloneNode => "clone-node",
        DOMMutationType::kImportNode => "import-node",
        DOMMutationType::kAppendChild => "append-child",
        DOMMutationType::kInsertBefore => "insert-before",
        DOMMutationType::kRemoveChild => "remove-child",
        DOMMutationType::kSetAttribute => "set-attribute",
        DOMMutationType::kRemoveAttribute => "remove-attribute",
        DOMMutationType::kRemoveAllAttributes => "remove-all-attributes",
        DOMMutationType::kSetTextContent => "set-text-content",
        DOMMutationType::kReplaceCharacterData => "replace-character-data",
        DOMMutationType::kDeleteRangeContents => "delete-range-contents",
        DOMMutationType::kInsertRangeNode => "insert-range-node",
        DOMMutationType::kSetInnerHTML => "set-inner-html",
        DOMMutationType::kSetControlChecked => "set-control-checked",
        DOMMutationType::kSetControlIndeterminate => "set-control-indeterminate",
        DOMMutationType::kSetControlValue => "set-control-value",
        DOMMutationType::kSetControlUserEdited => "set-control-user-edited",
        DOMMutationType::kSetControlAutofillState => "set-control-autofill-state",
        DOMMutationType::kSetNonDirtyControlValue => "set-non-dirty-control-value",
        DOMMutationType::kSetControlCheckednessDirty => "set-control-checkedness-dirty",
        DOMMutationType::kSetControlNeedsValidityCheck => "set-control-needs-validity-check",
        DOMMutationType::kResetOutput => "reset-output",
        DOMMutationType::kSetInputFiles => "set-input-files",
        DOMMutationType::kSetTextControlInnerEditorValue => "set-text-control-inner-editor-value",
        DOMMutationType::kSyncTextControlValueFromInnerEditor => {
            "sync-text-control-value-from-inner-editor"
        }
        DOMMutationType::kSetOptionSelected => "set-option-selected",
        DOMMutationType::kSetOptionSelectedState => "set-option-selected-state",
        DOMMutationType::kSetOptionDirty => "set-option-dirty",
        DOMMutationType::kUpdateOptionMutationObserver => "update-option-mutation-observer",
        DOMMutationType::kSetSelectLastOnChangeOption => "set-select-last-on-change-option",
        DOMMutationType::kUpdateSelectSelectedcontents => "update-select-selectedcontents",
        DOMMutationType::kSelectOption => "select-option",
        DOMMutationType::kReplaceChild => "replace-child",
        DOMMutationType::kSetOuterHTML => "set-outer-html",
        DOMMutationType::kInsertNodes => "insert-nodes",
        DOMMutationType::kNormalize => "normalize",
        DOMMutationType::kSetDialogModal => "set-dialog-modal",
        DOMMutationType::kSetDialogReturnValue => "set-dialog-return-value",
        DOMMutationType::kSetPopoverOpen => "set-popover-open",
        DOMMutationType::kRequestFullscreen => "request-fullscreen",
        DOMMutationType::kExitFullscreen => "exit-fullscreen",
        DOMMutationType::kAssignSlotNodes => "assign-slot-nodes",
        DOMMutationType::kNotifyInlineStyleUnchanged => "notify-inline-style-unchanged",
        DOMMutationType::kCreateDocumentType => "create-document-type",
        DOMMutationType::kCreateXMLDocument => "create-xml-document",
        DOMMutationType::kSplitText => "split-text",
        DOMMutationType::kInsertAdjacentHTML => "insert-adjacent-html",
        DOMMutationType::kParseFromString => "parse-from-string",
        DOMMutationType::kAdoptNode => "adopt-node",
    }
}

// cpp: dom/dom_mutation.cc:175-175
pub fn DOMMutationTypeNameRaw(value: u8) -> &'static str {
    [
        DOMMutationType::kParseDocument,
        DOMMutationType::kCreateDocument,
        DOMMutationType::kCreateElement,
        DOMMutationType::kCreateText,
        DOMMutationType::kCreateComment,
        DOMMutationType::kCreateFragment,
        DOMMutationType::kAttachShadowRoot,
        DOMMutationType::kSetShadowReferenceTarget,
        DOMMutationType::kCloneNode,
        DOMMutationType::kImportNode,
        DOMMutationType::kAppendChild,
        DOMMutationType::kInsertBefore,
        DOMMutationType::kRemoveChild,
        DOMMutationType::kSetAttribute,
        DOMMutationType::kRemoveAttribute,
        DOMMutationType::kSetTextContent,
        DOMMutationType::kSetInnerHTML,
        DOMMutationType::kSetControlChecked,
        DOMMutationType::kSetControlValue,
        DOMMutationType::kSetInputFiles,
        DOMMutationType::kSetControlIndeterminate,
        DOMMutationType::kSetDialogModal,
        DOMMutationType::kSetPopoverOpen,
        DOMMutationType::kRequestFullscreen,
        DOMMutationType::kExitFullscreen,
        DOMMutationType::kAssignSlotNodes,
        DOMMutationType::kNotifyInlineStyleUnchanged,
        DOMMutationType::kSetTextControlInnerEditorValue,
        DOMMutationType::kSyncTextControlValueFromInnerEditor,
        DOMMutationType::kReplaceCharacterData,
        DOMMutationType::kDeleteRangeContents,
        DOMMutationType::kInsertRangeNode,
        DOMMutationType::kSetOptionSelected,
        DOMMutationType::kSetControlUserEdited,
        DOMMutationType::kSetControlAutofillState,
        DOMMutationType::kSetNonDirtyControlValue,
        DOMMutationType::kSetControlCheckednessDirty,
        DOMMutationType::kSetControlNeedsValidityCheck,
        DOMMutationType::kResetOutput,
        DOMMutationType::kSetOptionSelectedState,
        DOMMutationType::kSetOptionDirty,
        DOMMutationType::kUpdateOptionMutationObserver,
        DOMMutationType::kSetSelectLastOnChangeOption,
        DOMMutationType::kUpdateSelectSelectedcontents,
        DOMMutationType::kSelectOption,
        DOMMutationType::kReplaceChild,
        DOMMutationType::kSetOuterHTML,
        DOMMutationType::kInsertNodes,
        DOMMutationType::kNormalize,
    ]
    .into_iter()
    .find(|kind| *kind as u8 == value)
    .map_or("unknown", DOMMutationTypeName)
}
