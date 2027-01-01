// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: edit_command.h:54-80 (EditCommand::GetDocument); the Node / Element /
// CharacterData mutation calls the elementary commands make
// (append_node_command.cc:34-56, insert_node_before_command.cc:37-84,
// remove_node_command.cc:36-101, split_text_node_command.cc:36-111,
// split_element_command.cc:35-108, delete_from_text_node_command.cc:35-76,
// set_node_attribute_command.cc:35-56, set_character_data_command.cc:26-79);
// ReplacementFragment::RemoveNode / IsInterchangeHTMLBRElement
// (replace_selection_command.cc:117-128,426-454).
//! The Document every editing command holds. Blink's commands keep
//! `Member<Document>` and call Node / Element / CharacterData directly; here
//! the command holds the frame's live document owner and its synchronous
//! DOMMutation emitter, reads the DOM concretely and writes every mutation
//! through that one emitter at the point Blink mutates (no buffering).
use super::{
    edit_command::PasswordEchoBehavior,
    paragraph_editing_context::{EditResult, EditingAborted},
    simple_edit_commands::PasswordEchoSettings,
};
use crate::core::editing::position::{Position, PositionDOM, PositionTree};
use dom::{
    dom_mutation::{DOMMutation, DOMMutationType},
    persistent_document::DOMNode,
    DOMNodeType, DOM,
};
use foundation::{AtomicString, QualifiedName};
use std::{cell::RefCell, rc::Rc};

/// The frame's live document owner (`Document`).
pub type EditingDocumentOwner = Rc<RefCell<DOM>>;
/// The frame's synchronous DOMMutation emitter: each call runs the mutation
/// and its synchronous DOM effects before it returns.
pub type EditingDOMMutationEmitter = Rc<dyn Fn(&DOMMutation)>;

/// The Document members the DOM arena does not own: the frame's lifecycle
/// barrier (`Document::UpdateStyleAndLayout{,Tree}`, document.h:614-640),
/// `Document::GetFrame` and the Document's `DocumentMarkerController`
/// (`Document::Markers`, document.h:1147): the frame's FrameEditingLifecycle,
/// which the commands call where Blink does.
type EditingDocumentLifecycle =
    crate::core::editing::frame_editing::FrameEditingLifecycle;

/// An attribute value as Element stores it: the text, or for `style` the
/// compiled inline declaration (`Element::InlineStyle`).
#[derive(Clone)]
pub enum EditingAttributeValue {
    Text(Rc<[u16]>),
    Inline(cssom::CSSInlineStyle),
}

pub struct EditingDocument {
    owner: EditingDocumentOwner,
    emit: EditingDOMMutationEmitter,
    /// The Document's identity when the command started; a navigation that
    /// replaces it aborts the command (EditingState::Abort).
    identity: u128,
    lifecycle: Rc<EditingDocumentLifecycle>,
    password_echo: PasswordEchoSettings,
}
impl EditingDocument {
    pub(crate) fn new(
        owner: EditingDocumentOwner,
        emit: EditingDOMMutationEmitter,
        lifecycle: Rc<EditingDocumentLifecycle>,
    ) -> Self {
        let identity = owner.borrow().GetDocument().RootHandle().Identity();
        Self {
            owner,
            emit,
            identity,
            lifecycle,
            // Settings.json5:80-95: password echo is off unless the
            // embedding supplies LayoutText's reveal capability.
            password_echo: PasswordEchoSettings::default(),
        }
    }
    pub fn Owner(&self) -> &EditingDocumentOwner {
        &self.owner
    }
    /// The Document is still the active one the command started on.
    pub fn Alive(&self) -> bool {
        let owner = self.owner.borrow();
        owner.GetDocument().IsActive()
            && owner.GetDocument().RootHandle().Identity() == self.identity
    }
    pub fn Read<T>(
        &self,
        node: u64,
        read: impl FnOnce(&dom::Document, &DOMNode, usize) -> T,
    ) -> Option<T> {
        let owner = self.owner.borrow();
        let document = owner.GetDocument();
        let index = document.FindNodeById(node)?;
        Some(read(document, document.Node(index), index))
    }
    /// One synchronous DOM mutation through the frame's emitter; false when
    /// the Document went away before or during it.
    pub fn Mutation(&self, mutation: DOMMutation) -> bool {
        if !self.Alive() {
            return false;
        }
        (self.emit)(&mutation);
        self.Alive()
    }
    pub fn FreshId(&self) -> u64 {
        self.owner.borrow().GetDocument().NextNodeId()
    }
    fn DocumentId(&self) -> u64 {
        let owner = self.owner.borrow();
        let document = owner.GetDocument();
        document.Node(document.Root()).Id()
    }

    // Document::CreateElement / CreateTextNode / Node::cloneNode.
    pub fn CreateElement(&self, tag: &str) -> u64 {
        self.CreateQualified(&QualifiedName::new(
            Default::default(),
            AtomicString::from_str(tag),
            AtomicString::from_str("http://www.w3.org/1999/xhtml"),
        ))
    }
    pub fn CreateQualified(&self, tag: &QualifiedName) -> u64 {
        let node = self.FreshId();
        self.Mutation(DOMMutation {
            mutation_type: DOMMutationType::kCreateElement,
            target_node_id: self.DocumentId(),
            child_node_id: node,
            qualified_name: Some(tag.clone()),
            name: tag.LocalName().Utf8(),
            namespace_uri: tag.NamespaceURI().Utf8(),
            ..Default::default()
        });
        node
    }
    pub fn CreateSpan(&self) -> u64 {
        self.CreateElement("span")
    }
    pub fn CreateText(&self, text: &[u16]) -> u64 {
        let node = self.FreshId();
        self.Mutation(DOMMutation {
            mutation_type: DOMMutationType::kCreateText,
            target_node_id: self.DocumentId(),
            child_node_id: node,
            utf16_value: Some(Rc::from(text)),
            ..Default::default()
        });
        node
    }
    pub fn CloneNode(&self, node: u64, deep: bool) -> Option<u64> {
        let clone = self.FreshId();
        self.Mutation(DOMMutation {
            mutation_type: DOMMutationType::kCloneNode,
            target_node_id: node,
            child_node_id: clone,
            bool_value: deep,
            ..Default::default()
        })
        .then_some(clone)
    }
    /// Element::CloneWithoutChildren; the clone's identity is returned even
    /// when the Document went away during the mutation (callers check it).
    pub fn CloneWithoutChildren(&self, node: u64) -> u64 {
        let clone = self.FreshId();
        self.Mutation(DOMMutation {
            mutation_type: DOMMutationType::kCloneNode,
            target_node_id: node,
            child_node_id: clone,
            bool_value: false,
            ..Default::default()
        });
        clone
    }
    /// The node exists in the Document's arena.
    pub fn Exists(&self, node: u64) -> bool {
        self.Read(node, |_, _, _| ()).is_some()
    }

    // Node tree reads.
    pub fn Parent(&self, node: &u64) -> Option<u64> {
        PositionTree::Parent(self, node)
    }
    pub fn NextSibling(&self, node: &u64) -> Option<u64> {
        PositionTree::NextSibling(self, node)
    }
    pub fn FirstChild(&self, node: &u64) -> Option<u64> {
        PositionTree::ChildAt(self, node, 0)
    }
    pub fn LastChild(&self, node: &u64) -> Option<u64> {
        PositionTree::ChildAt(self, node, PositionTree::ChildCount(self, node).checked_sub(1)?)
    }
    pub fn Children(&self, node: &u64) -> Vec<u64> {
        self.Read(*node, |d, n, _| {
            n.Children().iter().map(|i| d.Node(*i).Id()).collect()
        })
        .unwrap_or_default()
    }
    pub fn DocumentElement(&self) -> Option<u64> {
        let owner = self.owner.borrow();
        let document = owner.GetDocument();
        document.DocumentElement().map(|i| document.Node(i).Id())
    }
    /// Node::isConnected.
    pub fn IsConnected(&self, node: &u64) -> bool {
        PositionDOM::IsConnected(self, node)
    }
    /// IsEditable(node) (editing_utilities.cc).
    pub fn IsEditable(&self, node: &u64) -> bool {
        let owner = self.owner.borrow();
        dom_values::editable::IsEditable(
            &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
            *node,
            Default::default(),
        )
    }
    /// RootEditableElement(node) (editing_utilities.cc).
    pub fn RootEditable(&self, node: u64) -> Option<u64> {
        let owner = self.owner.borrow();
        dom_values::editable::RootEditableElement(
            &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
            node,
            Default::default(),
        )
    }
    /// Node::GetDocument().IsActive() for a node of this Document.
    pub fn InActiveDocument(&self, node: &u64) -> bool {
        self.IsConnected(node)
    }
    /// Document::GetFrame() for this Document.
    pub fn HasFrame(&self) -> bool {
        self.Alive() && self.lifecycle.HasFrame()
    }
    pub fn HasDocumentElement(&self) -> bool {
        self.DocumentElement().is_some()
    }
    /// The placeholder `<br>` TextAreaEmptyPlaceholderBreak keeps.
    // remove_node_command.cc:63-70,80-94 and text_control_element.cc:1003-1007.
    // Ordinary BRs remain valid insertion anchors when undo restores a sibling.
    pub fn IsPlaceholderBreak(&self, node: &u64) -> bool {
        self.Read(*node, |document, _, index| document.TextControlIsPlaceholderBreak(index))
            .unwrap_or(false)
    }
    pub fn HasHTMLTag(&self, node: u64, tag: &str) -> bool {
        self.Read(node, |_, n, _| n.IsHTMLElement(tag)).unwrap_or(false)
    }
    pub fn IsElement(&self, node: u64) -> bool {
        self.Read(node, |_, n, _| n.Type() == DOMNodeType::kElement)
            .unwrap_or(false)
    }
    pub fn HasAttributes(&self, node: u64) -> bool {
        self.Read(node, |_, n, _| !n.Attributes().is_empty())
            .unwrap_or(false)
    }
    pub fn AttributeEquals(&self, node: u64, name: &str, value: &str) -> bool {
        self.Read(node, |_, n, _| {
            n.FindAttribute(name)
                .is_some_and(|attribute| attribute.value == value)
        })
        .unwrap_or(false)
    }
    /// CharacterData::data().
    pub fn Text(&self, node: &u64) -> Rc<[u16]> {
        self.Read(*node, |d, _, i| Rc::from(d.CharacterDataUTF16Slice(i)))
            .unwrap_or_else(|| Rc::from([]))
    }
    pub fn TextCodeUnit(&self, node: u64, offset: usize) -> Option<u16> {
        self.Read(node, |d, _, i| d.CharacterDataUTF16(i).get(offset).copied())
            .flatten()
    }

    // Lifecycle and markers (Document members outside the DOM arena).
    pub fn UpdateStyleAndLayoutTree(&self) {
        self.lifecycle.UpdateStyleAndLayout();
    }
    pub fn UpdateStyleAndLayout(&self) {
        self.lifecycle.UpdateStyleAndLayout();
    }
    pub fn MoveMarkers(&self, from: &u64, length: usize, to: &u64) {
        self.lifecycle.MoveMarkers(*from, length, *to);
    }
    pub fn ShouldEchoPassword(&self, behavior: PasswordEchoBehavior) -> bool {
        self.password_echo.ShouldEchoPassword(behavior)
    }
    /// LayoutText::MomentarilyRevealLastTypedCharacter
    /// (insert_into_text_node_command.cc:64-74). Reached only when password
    /// echo is enabled, which needs the embedding's reveal capability.
    pub fn MomentarilyRevealLastTypedCharacterIfSecure(&self, _node: &u64, _offset: usize) {
        debug_assert!(
            false,
            "password echo is disabled without the native reveal capability"
        );
    }

    // ContainerNode / CharacterData / Element mutations, each one
    // synchronous DOMMutation through the frame's emitter.
    pub fn AppendChild(&self, parent: &u64, node: &u64) -> bool {
        self.Mutation(DOMMutation {
            mutation_type: DOMMutationType::kAppendChild,
            target_node_id: *parent,
            child_node_id: *node,
            ..Default::default()
        })
    }
    pub fn InsertBefore(&self, parent: &u64, node: &u64, reference: Option<&u64>) -> bool {
        self.Mutation(DOMMutation {
            mutation_type: DOMMutationType::kInsertBefore,
            target_node_id: *parent,
            child_node_id: *node,
            before_node_id: reference.copied().unwrap_or(0),
            ..Default::default()
        })
    }
    /// Node::remove().
    pub fn Remove(&self, node: &u64) -> bool {
        let Some(parent) = PositionTree::Parent(self, node) else {
            return true;
        };
        self.Mutation(DOMMutation {
            mutation_type: DOMMutationType::kRemoveChild,
            target_node_id: parent,
            child_node_id: *node,
            ..Default::default()
        })
    }
    /// CharacterData::replaceData().
    pub fn ReplaceText(&self, node: &u64, offset: usize, count: usize, text: &[u16]) -> bool {
        self.Mutation(DOMMutation {
            mutation_type: DOMMutationType::kReplaceCharacterData,
            target_node_id: *node,
            offset,
            count,
            utf16_value: Some(Rc::from(text)),
            ..Default::default()
        })
    }
    /// Element::getAttribute; `style` reads the compiled inline declaration.
    pub fn Attribute(&self, node: &u64, name: &QualifiedName) -> Option<EditingAttributeValue> {
        self.Read(*node, |_, n, _| {
            n.AttributeValueUTF16Slice(&name.LocalName().Utf8()).map(|value| {
                if name.LocalName().EqualsUtf8("style") {
                    EditingAttributeValue::Inline(n.InlineStyle())
                } else {
                    EditingAttributeValue::Text(Rc::from(value))
                }
            })
        })
        .flatten()
    }
    /// Element::Attributes(), captured before synchronous attribute callbacks.
    pub fn Attributes(&self, node: &u64) -> Vec<(QualifiedName, EditingAttributeValue)> {
        self.Read(*node, |_, n, _| {
            n.AttributesUTF16()
                .iter()
                .map(|attribute| {
                    let name = attribute.name.clone();
                    let value = if name.LocalName().EqualsUtf8("style") && name.NamespaceURI().empty()
                    {
                        EditingAttributeValue::Inline(n.InlineStyle())
                    } else {
                        EditingAttributeValue::Text(Rc::from(attribute.value.as_ref()))
                    };
                    (name, value)
                })
                .collect()
        })
        .unwrap_or_default()
    }
    /// Element::setAttribute / removeAttribute.
    pub fn SetAttribute(
        &self,
        node: &u64,
        name: &QualifiedName,
        value: Option<&EditingAttributeValue>,
    ) {
        self.Mutation(DOMMutation {
            mutation_type: if value.is_some() {
                DOMMutationType::kSetAttribute
            } else {
                DOMMutationType::kRemoveAttribute
            },
            target_node_id: *node,
            qualified_name: Some(name.clone()),
            // DOMMutation retains the QualifiedName as the authoritative
            // identity and the scalar fields as mutation/lifecycle metadata.
            // Keep both projections synchronized just like Element's
            // QualifiedName-backed AttributeModificationParams.
            name: name.LocalName().Utf8(),
            prefix: name.Prefix().Utf8(),
            namespace_uri: name.NamespaceURI().Utf8(),
            utf16_value: value.map(|value| match value {
                EditingAttributeValue::Text(text) => text.clone(),
                EditingAttributeValue::Inline(style) => Rc::from(style.SourceTextUTF16()),
            }),
            inline_style: value.and_then(|value| match value {
                EditingAttributeValue::Inline(style) => Some(style.clone()),
                _ => None,
            }),
            ..Default::default()
        });
    }

    /// ComparePositions (editing_utilities.cc) over the Document's boundary
    /// points; None when either position has no anchor or they are in
    /// different trees.
    pub fn Compare(&self, a: &Position<u64>, b: &Position<u64>) -> Option<std::cmp::Ordering> {
        let a = a.ToOffsetInAnchor(self);
        let b = b.ToOffsetInAnchor(self);
        self.owner
            .borrow()
            .GetDocument()
            .CompareBoundaryPoints(
                dom::DOMBoundaryPoint {
                    node_id: *a.AnchorNode()?,
                    offset: a.OffsetInAnchor(),
                },
                dom::DOMBoundaryPoint {
                    node_id: *b.AnchorNode()?,
                    offset: b.OffsetInAnchor(),
                },
            )
            .ok()
    }
    // Node::textContent (node.cc:2388-2404). A fragment collects descendant
    // text. A Text node already has an immutable CharacterData owner.
    pub fn FragmentTextContent(&self, fragment: u64) -> Rc<[u16]> {
        self.Read(fragment, |d, _, i| d.TextContentUTF16(i)).unwrap_or_default()
    }
    pub fn TextNodeData(&self, node: u64) -> Option<dom::persistent_document::CharacterData> {
        self.Read(node, |d, n, i| {
            (n.Type() == DOMNodeType::kText).then(|| d.CharacterDataUTF16(i))
        }).flatten()
    }
    /// EnclosingTextControl(node) (text_control_element.cc): the nearest
    /// textarea or text-field input through shadow hosts, and whether it is a
    /// textarea.
    pub fn EnclosingTextControl(&self, node: u64) -> Option<(u64, bool)> {
        self.Read(node, |d, _, i| {
            let mut node = Some(i);
            while let Some(i) = node {
                let n = d.Node(i);
                if n.IsHTMLElement("textarea")
                    || d.InputType(i).is_some_and(
                        dom::persistent_document::DOMInputType::IsTextFieldInputType,
                    )
                {
                    return Some((n.Id(), n.IsHTMLElement("textarea")));
                }
                node = n.Parent().or_else(|| d.OwnerShadowHost(i));
            }
            None
        })
        .flatten()
    }
    /// UpdateFragmentForTextArea builds detached nodes outside undo history.
    /// A declined allocation must not feed a reserved id into the next edit.
    pub fn CreateDocumentFragment(&self) -> EditResult<u64> {
        let node = self.FreshId();
        let applied = self.Mutation(DOMMutation {
            mutation_type: DOMMutationType::kCreateFragment,
            target_node_id: self.DocumentId(),
            child_node_id: node,
            ..Default::default()
        });
        (applied && self.Read(node, |_, n, _| n.Type() == DOMNodeType::kDocumentFragment) == Some(true))
            .then_some(node)
            .ok_or(EditingAborted)
    }
    pub fn AppendTextOrBr(&self, text: &[u16], fragment: u64) -> EditResult {
        let before = self.ChildCount(&fragment);
        let applied = self.Mutation(DOMMutation {
            mutation_type: DOMMutationType::kAppendTextOrBr,
            target_node_id: fragment,
            utf16_value: Some(Rc::from(text)),
            ..Default::default()
        });
        (applied && (text.is_empty() || self.ChildCount(&fragment) > before))
            .then_some(())
            .ok_or(EditingAborted)
    }

    // ReplacementFragment (replace_selection_command.cc:117-128,426-454).
    /// IsInterchangeHTMLBRElement: `<br class="Apple-interchange-newline">`.
    pub fn IsInterchangeNewline(&self, node: u64) -> bool {
        self.HasHTMLTag(node, "br")
            && self.AttributeEquals(node, "class", "Apple-interchange-newline")
    }
    /// ReplacementFragment::RemoveNode uses parent->RemoveChild for both
    /// the detached fragment and the connected test-rendering holder.
    pub fn RemoveFragmentNode(&self, node: u64) -> EditResult {
        (self.Exists(node) && self.Remove(&node) && self.Parent(&node).is_none())
            .then_some(())
            .ok_or(EditingAborted)
    }
}

impl PositionTree for EditingDocument {
    type Node = u64;
    fn Parent(&self, node: &u64) -> Option<u64> {
        self.Read(*node, |d, n, _| n.Parent().map(|i| d.Node(i).Id()))
            .flatten()
    }
    fn ChildAt(&self, node: &u64, index: usize) -> Option<u64> {
        self.Read(*node, |d, n, _| {
            n.Children().get(index).map(|i| d.Node(*i).Id())
        })
        .flatten()
    }
    fn ChildCount(&self, node: &u64) -> usize {
        self.Read(*node, |_, n, _| n.Children().len()).unwrap_or(0)
    }
    fn NodeIndex(&self, node: &u64) -> usize {
        let Some(parent) = PositionTree::Parent(self, node) else {
            return 0;
        };
        self.Read(parent, |d, n, _| {
            n.Children()
                .iter()
                .position(|i| d.Node(*i).Id() == *node)
                .unwrap_or(0)
        })
        .unwrap_or(0)
    }
    fn PreviousSibling(&self, node: &u64) -> Option<u64> {
        PositionTree::ChildAt(
            self,
            &PositionTree::Parent(self, node)?,
            PositionTree::NodeIndex(self, node).checked_sub(1)?,
        )
    }
    fn NextSibling(&self, node: &u64) -> Option<u64> {
        PositionTree::ChildAt(
            self,
            &PositionTree::Parent(self, node)?,
            PositionTree::NodeIndex(self, node) + 1,
        )
    }
    fn IsText(&self, node: &u64) -> bool {
        self.Read(*node, |_, n, _| n.Type() == DOMNodeType::kText)
            .unwrap_or(false)
    }
    fn CharacterDataLength(&self, node: &u64) -> Option<usize> {
        self.Read(*node, |d, n, i| {
            matches!(
                n.Type(),
                DOMNodeType::kText | DOMNodeType::kComment | DOMNodeType::kProcessingInstruction
            )
            .then(|| d.CharacterDataUTF16(i).len())
        })
        .flatten()
    }
}
impl PositionDOM for EditingDocument {
    fn EditingIgnoresContent(&self, node: &u64) -> bool {
        self.Read(*node, |d, _, i| d.EditingIgnoresContent(i))
            .unwrap_or(false)
    }
    fn IsDisplayInsideTable(&self, node: &u64) -> bool {
        self.Read(*node, |d, _, i| d.IsHTMLTableElementForEditing(i))
            .unwrap_or(false)
    }
    fn IsConnected(&self, node: &u64) -> bool {
        self.Read(*node, |d, _, i| d.IsConnectedToDocument(i))
            .unwrap_or(false)
    }
    fn DocumentIdentity(&self, node: &u64) -> u128 {
        self.Read(*node, |d, _, i| d.NodeDocumentHandle(i).Identity())
            .unwrap_or(0)
    }
    fn LastDOMOffsetForEditing(&self, node: &u64) -> usize {
        self.Read(*node, |d, _, i| d.LastOffsetForEditing(i))
            .unwrap_or(0)
    }
}
