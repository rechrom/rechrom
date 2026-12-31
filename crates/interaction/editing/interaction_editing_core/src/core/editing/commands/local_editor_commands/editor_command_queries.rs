//! EditorCommand queries use the descriptor and the live FrameSelection/Editor.
use crate::core::editing::editing_event_dispatch::{EditorCommandError, EditingEventDispatch};
use crate::core::editing::local_frame_selection::{CompositionTextQuery as Q, CompositionTextResult as R};
use crate::core::editing::commands::editor_command_table::*;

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
        self.0
            .InputMethodState()
            .as_ref()
            .is_some_and(|s| s.GetActiveEditContext().is_some())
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
    pub(crate) fn PasteSupported(&self) -> bool {
        self.CanReadClipboard(EditorCommandSource::kDom)
    }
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
    pub fn SelectionHasFocus(&self) -> bool {
        matches!(
            self.0.FrameSelection().CompositionText(Q::SelectionFocus {
                selection: self.0.FrameSelection().Current(),
                focused: self.0.KeyboardState().borrow().focused_element.map(dom::Element::Id)
            }),
            Some(R::SelectionFocus(true))
        )
    }
    pub(crate) fn IsCaret(&self) -> bool {
        self.0
            .FrameSelection()
            .CreateVisibleSelection(self.0.FrameSelection().Current())
            .is_some_and(|s| s.anchor == s.focus)
    }
    pub(crate) fn IsRange(&self) -> bool {
        self.0
            .FrameSelection()
            .CreateVisibleSelection(self.0.FrameSelection().Current())
            .is_some_and(|s| s.anchor != s.focus)
    }
    pub(crate) fn CanEdit(&self) -> bool {
        self.0
            .FrameSelection()
            .VisibleSelectionRootEditableElement()
            .is_some()
    }
    pub(crate) fn CanEditRichly(&self) -> bool {
        self.CanEdit() && self.0.FrameSelection().CanEditRichly()
    }
    pub(crate) fn HasMark(&self) -> bool {
        self.0.EditingOwners().ime_typing.editor.Mark().is_some()
    }
    pub(crate) fn CanUndo(&self) -> bool {
        self.0
            .EditingOwners()
            .ime_typing
            .editor
            .GetUndoStack()
            .CanUndo()
    }
    pub(crate) fn CanRedo(&self) -> bool {
        self.0
            .EditingOwners()
            .ime_typing
            .editor
            .GetUndoStack()
            .CanRedo()
    }
    pub(crate) fn SelectAllEnabled(&self, source: EditorCommandSource) -> Result<bool, &'static str> {
        match self.0.FrameSelection().CompositionText(Q::SelectAllFacts { selection: self.0.FrameSelection().Current(), focused: self.0.KeyboardState().borrow().focused_element.map(dom::Element::Id) }) {
            Some(R::SelectAllFacts(facts)) => Ok(crate::core::editing::frame_selection_select_all::EnabledSelectAllForSource(&facts, if source == EditorCommandSource::kDom { crate::core::editing::set_selection_options::SetSelectionBy::kSystem } else { crate::core::editing::set_selection_options::SetSelectionBy::kUser })),
            _ => Err("resident SelectAll geometry"),
        }
    }
}
impl<'d> dyn EditingEventDispatch + 'd {
    pub fn TidyUpHtmlStructure(&self) -> Result<(), EditorCommandError> {
        self.FrameSelection().PrepareEditing();
        TidyUpHtmlStructure(&CommandQuery(self)).map_err(EditorCommandError::RequiredPort)
    }
}
