//! FrameSelection, Editor and live DOM operations used by editing commands.
use crate::core::editing::editing_event_dispatch::{EditorCommandError, EditingEventDispatch};
use crate::core::editing::commands::command::EditorCommandSource;

pub struct CommandQuery<'a>(pub &'a dyn EditingEventDispatch);
/// editing_commands_utilities.cc TidyUpHtmlStructure's document leaves.
impl CommandQuery<'_> {
    pub(crate) fn DocumentNode(&self) -> u64 {
        self.0.Document().borrow().GetDocument().RootHandle().Id()
    }
    pub(crate) fn DocumentElement(&self) -> Option<u64> {
        let owner = self.0.Document().borrow();
        let d = owner.GetDocument();
        Some(d.Node(d.DocumentElement()?).Id())
    }
    pub fn IsEditable(&self, node: u64) -> bool {
        dom_values::editable::IsEditable(
            &dom::persistent_document::DOMEditableFacts(self.0.Document().borrow().GetDocument()),
            node,
            Default::default(),
        )
    }
    pub(crate) fn IsHTMLElement(&self, node: u64, tag: &str) -> bool {
        self.IsTag(node, tag)
    }
    pub(crate) fn CreateHTMLElement(&self, tag: &str) -> Result<u64, &'static str> {
        let node = self.0.Document().borrow().GetDocument().NextNodeId();
        let name = foundation::QualifiedName::new(
            Default::default(),
            foundation::AtomicString::from_str(tag),
            foundation::AtomicString::from_str("http://www.w3.org/1999/xhtml"),
        );
        (self.0.EditorCommandMutationEmitter())(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kCreateElement,
            target_node_id: self.DocumentNode(),
            child_node_id: node,
            qualified_name: Some(name),
            name: tag.into(),
            namespace_uri: "http://www.w3.org/1999/xhtml".into(),
            ..Default::default()
        });
        self.0
            .Document()
            .borrow()
            .GetDocument()
            .FindNodeById(node)
            .map(|_| node)
            .ok_or("Document command element mutation")
    }
    pub(crate) fn AppendChild(&self, parent: u64, child: u64) -> Result<(), &'static str> {
        (self.0.EditorCommandMutationEmitter())(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kAppendChild,
            target_node_id: parent,
            child_node_id: child,
            ..Default::default()
        });
        if self.Parent(child) == Some(parent) {
            Ok(())
        } else {
            Err("Document command append mutation")
        }
    }
}
/// Live selection and tree reads shared by block and CSS commands.
impl CommandQuery<'_> {
    pub fn Contains(&self, ancestor: u64, mut node: u64) -> bool {
        loop {
            if node == ancestor {
                return true;
            }
            let Some(parent) = self.Parent(node) else {
                return false;
            };
            node = parent;
        }
    }
    pub fn IsTag(&self, node: u64, tag: &str) -> bool {
        let owner = self.0.Document().borrow();
        let d = owner.GetDocument();
        d.FindNodeById(node)
            .is_some_and(|i| d.Node(i).IsHTMLElement(tag))
    }
    pub fn RootEditableElement(&self, node: u64) -> Option<u64> {
        dom_values::editable::RootEditableElement(
            &dom::persistent_document::DOMEditableFacts(self.0.Document().borrow().GetDocument()),
            node,
            Default::default(),
        )
    }
    pub fn HasActiveEditContext(&self) -> bool {
        self.0.GetActiveEditContext().is_some()
    }
    pub fn HasEditableLayout(&self, node: u64) -> bool {
        self.0.FrameSelection().HasLayoutObject(node) && self.IsEditable(node)
    }
    pub fn Selection(&self) -> Option<(u64, u64, bool)> {
        let selection = self
            .0
            .FrameSelection()
            .CreateVisibleSelection(self.0.FrameSelection().Current())?;
        let mut start = dom::DOMBoundaryPoint {
            node_id: selection.anchor.node_id?,
            offset: selection.anchor.offset,
        };
        let mut end = dom::DOMBoundaryPoint {
            node_id: selection.focus.node_id?,
            offset: selection.focus.offset,
        };
        let owner = self.0.Document().borrow();
        let d = owner.GetDocument();
        if d.CompareBoundaryPoints(start, end).ok()? == std::cmp::Ordering::Greater {
            std::mem::swap(&mut start, &mut end);
        }
        // VisibleSelectionStartAnchor shares FrameSelection's canonical visible
        // position normalization, including a range beginning at a text end.
        let start_node = self
            .0
            .FrameSelection()
            .VisibleSelectionStartAnchor(
                &crate::core::editing::local_frame_selection::FrameSelectionValue(Some(selection)),
            )
            .unwrap_or(start.node_id);
        Some((start_node, end.node_id, selection.anchor == selection.focus))
    }
    pub fn NextNode(&self, node: u64) -> Option<u64> {
        let owner = self.0.Document().borrow();
        let d = owner.GetDocument();
        let mut index = d.FindNodeById(node)?;
        if let Some(child) = d.Node(index).Children().first() {
            return Some(d.Node(*child).Id());
        }
        while let Some(parent) = d.Node(index).Parent() {
            let children = d.Node(parent).Children();
            if let Some(next) = children
                .iter()
                .position(|child| *child == index)
                .and_then(|i| children.get(i + 1))
            {
                return Some(d.Node(*next).Id());
            }
            index = parent;
        }
        None
    }
    pub fn Parent(&self, node: u64) -> Option<u64> {
        let owner = self.0.Document().borrow();
        let d = owner.GetDocument();
        Some(d.Node(d.Node(d.FindNodeById(node)?).Parent()?).Id())
    }
}

/// EditorCommand::IsSupported / IsEnabled / CanExecute reads.
impl CommandQuery<'_> {
    pub fn CanReadClipboard(&self, source: EditorCommandSource) -> bool {
        use crate::core::editing::commands::clipboard_commands;
        clipboard_commands::CanReadClipboard(self.0.FrameSelection().ClipboardAccessPolicy(), source)
    }
    pub fn CanWriteClipboard(&self, source: EditorCommandSource) -> bool {
        use crate::core::editing::commands::clipboard_commands;
        let policy = self.0.FrameSelection().ClipboardAccessPolicy();
        if clipboard_commands::CanWriteClipboard(policy, source, false) {
            return true;
        }
        // clipboard_commands.cc:135-148. Listeners can consume activation
        // between the enabled check and the disabled-command fallback.
        clipboard_commands::CanWriteClipboard(policy, source, self.0.HasTransientUserActivation())
    }
    /// Recheck the live editor before a binding or transpose changes text
    /// (editor_command.cc:964-1037,1202-1226). A focused text control also
    /// needs a valid caret, which a visible editable root alone cannot prove.
    pub fn CanExecuteEditingCommand(&self) -> bool {
        use crate::core::editing::frame_editing::FrameEditingSelection;
        if self.HasActiveEditContext() {
            return true;
        }
        self.0.FrameSelection().PrepareEditing();
        let selection = FrameEditingSelection::ForFrame(self.0, self.0.KeyboardTargets().DocumentOwner());
        selection.CanEdit() && self.SelectionHasFocus()
    }

    pub fn SelectionHasFocus(&self) -> bool {
        self.0.SelectionHasFocus().unwrap_or(false)
    }
    pub fn IsCaret(&self) -> bool {
        self.0
            .FrameSelection()
            .CreateVisibleSelection(self.0.FrameSelection().Current())
            .is_some_and(|s| s.anchor == s.focus)
    }
    pub fn IsRange(&self) -> bool {
        self.0
            .FrameSelection()
            .CreateVisibleSelection(self.0.FrameSelection().Current())
            .is_some_and(|s| s.anchor != s.focus)
    }
    pub fn CanEdit(&self) -> bool {
        self.0
            .FrameSelection()
            .VisibleSelectionRootEditableElement()
            .is_some()
    }
    pub fn CanEditRichly(&self) -> bool {
        self.CanEdit() && self.0.FrameSelection().CanEditRichly()
    }
    pub fn HasMark(&self) -> bool {
        self.0.EditingOwners().ime_typing.editor.Mark().is_some()
    }
    pub fn SelectAllEnabled(&self, source: EditorCommandSource) -> Result<bool, &'static str> {
        use crate::core::editing::{
            frame_selection_select_all::EnabledSelectAllForSource,
            set_selection_options::SetSelectionBy,
        };
        let by = if source == EditorCommandSource::kDom {
            SetSelectionBy::kSystem
        } else {
            SetSelectionBy::kUser
        };
        let facts = self.0.SelectAllFacts().ok_or("resident SelectAll geometry")?;
        Ok(EnabledSelectAllForSource(&facts, by))
    }
}
/// editing_commands_utilities.cc:659-706. Mutation leaves retain the live DOM.
fn TidyUpHtmlStructure(c: &CommandQuery<'_>) -> Result<(), &'static str> {
    let current = c.DocumentElement();
    if !c.IsEditable(c.DocumentNode()) && !current.is_some_and(|node| c.IsEditable(node)) {
        return Ok(());
    }
    if current.is_some_and(|node| c.IsHTMLElement(node, "html")) {
        return Ok(());
    }
    let existing_head = current.filter(|node| c.IsHTMLElement(*node, "head"));
    let existing_body =
        current.filter(|node| c.IsHTMLElement(*node, "body") || c.IsHTMLElement(*node, "frameset"));
    let root = c.CreateHTMLElement("html")?;
    if let Some(head) = existing_head {
        c.AppendChild(root, head)?;
    }
    let body = match existing_body {
        Some(body) => body,
        None => c.CreateHTMLElement("body")?,
    };
    if let Some(current) = c.DocumentElement().filter(|current| *current != body) {
        c.AppendChild(body, current)?;
    }
    c.AppendChild(root, body)?;
    c.AppendChild(c.DocumentNode(), root)
}

impl<'d> dyn EditingEventDispatch + 'd {
    pub fn TidyUpHtmlStructure(&self) -> Result<(), EditorCommandError> {
        self.FrameSelection().PrepareEditing();
        TidyUpHtmlStructure(&CommandQuery(self)).map_err(EditorCommandError::RequiredPort)
    }
}
