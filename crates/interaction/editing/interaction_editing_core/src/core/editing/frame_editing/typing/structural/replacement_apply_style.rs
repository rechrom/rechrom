//! ApplyStyleCommand's native leaves share the existing elementary command,
//! compiled CSS declaration and CompositeEditCommand undo owners.
use super::*;
use crate::core::editing::commands::simple_edit_commands::MergeIdenticalElementsCommand;
use crate::core::editing::editing_boundaries;
impl StructuralCommand<'_> {
    pub fn SetApplyInlineStyle(&self, node: u64, style: &NativeEditingStyle) -> EditResult {
        self.SetInlineStyle(node, &style.declaration)
    }
    pub fn SetApplyAttribute(
        &self,
        node: u64,
        name: &QualifiedName,
        value: Option<Rc<[u16]>>,
    ) -> EditResult {
        self.Apply(Rc::new(SetNodeAttributeCommand::new(
            self.dom.editing.clone(),
            node,
            name.clone(),
            value.map(CommandAttributeValue::Text),
        )))
    }
    pub fn RemoveApplyAttribute(&self, node: u64, name: &str) -> EditResult {
        self.Apply(Rc::new(SetNodeAttributeCommand::new(
            self.dom.editing.clone(),
            node,
            QualifiedName::new(
                Default::default(),
                foundation::AtomicString::from_str(name),
                Default::default(),
            ),
            None,
        )))
    }
    pub fn ApplyHasAttribute(&self, node: u64, name: &str) -> bool {
        self.dom
            .Read(node, |_, n, _| n.FindAttribute(name).is_some())
            .unwrap_or(false)
    }
    pub fn ApplyAttributeCount(&self, node: u64) -> usize {
        self.dom
            .Read(node, |_, n, _| n.AttributesUTF16().len())
            .unwrap_or(0)
    }
    pub fn ApplyIsHTMLElement(&self, node: u64) -> bool {
        self.dom
            .Read(node, |_, n, _| {
                n.Type() == DOMNodeType::kElement && n.Namespace() == dom::DOMNamespace::kHTML
            })
            .unwrap_or(false)
    }
    pub fn ApplySameTag(&self, a: u64, b: u64) -> bool {
        let owner = self.dom.document.borrow();
        let d = owner.GetDocument();
        match (d.FindNodeById(a), d.FindNodeById(b)) {
            (Some(a), Some(b)) => d.Node(a).TagQName() == d.Node(b).TagQName(),
            _ => false,
        }
    }
    pub fn ApplyIdenticalElements(&self, a: u64, b: u64) -> bool {
        self.AreIdenticalElements(a, b)
    }
    pub fn ReplaceApplyElementWithSpan(&self, node: u64) -> EditResult<u64> {
        self.ReplaceWithSpan(node)
    }
    pub fn MergeApplyIdenticalElements(&self, left: u64, right: u64) -> EditResult {
        self.Apply(Rc::new(MergeIdenticalElementsCommand::new(
            self.dom.editing.clone(),
            left,
            right,
        )))
    }
    pub fn CreateApplyQualifiedElement(&self, name: &QualifiedName) -> EditResult<u64> {
        let node = self.dom.CreateQualified(name);
        self.dom.Read(node, |_, _, _| node).ok_or(EditingAborted)
    }
    pub fn SetApplyStyleSelection(&self, start: &Position<u64>, end: &Position<u64>) {
        self.SetEndingReplacementSelection(start, end)
    }
    pub fn StyleTextIndices(
        &self,
        root: u64,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult<[usize; 2]> {
        let start = start.ToOffsetInAnchor(self);
        let end = end.ToOffsetInAnchor(self);
        if start.IsNull() || end.IsNull() {
            return Err(EditingAborted);
        }
        self.dom
            .WithPositions(|ctx| ctx.StyleTextIndices(root, &start, &end))
            .ok_or(EditingAborted)
    }
    pub fn StylePositionsAtIndices(
        &self,
        root: u64,
        indices: [usize; 2],
    ) -> EditResult<Option<(Position<u64>, Position<u64>)>> {
        self.dom
            .WithPositions(|ctx| ctx.StylePositionsAtIndices(root, indices))
            .ok_or(EditingAborted)
    }
    pub fn ApplyVisiblyContained(
        &self,
        node: u64,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> bool {
        !start.IsNull()
            && !end.IsNull()
            && self
                .dom
                .WithPositions(|ctx| ctx.StyleVisiblyContained(node, start, end))
                .unwrap_or(false)
    }
    pub fn ApplyDistinctCandidate(&self, p: &Position<u64>, forward: bool) -> Position<u64> {
        if p.IsNull() {
            return Position::default();
        }
        self.dom
            .WithPositions(|ctx| {
                if forward {
                    editing_boundaries::NextVisuallyDistinctCandidate(ctx, p)
                } else {
                    editing_boundaries::PreviousVisuallyDistinctCandidate(ctx, p)
                }
            })
            .unwrap_or_default()
    }
    pub fn ApplyTextData(&self, node: u64) -> Vec<u16> {
        self.dom.editing.Text(&node).to_vec()
    }
    pub fn ApplyHasRenderedDescendants(&self, node: u64) -> bool {
        self.dom
            .WithPositions(|ctx| ctx.HasRenderedDescendants(node))
            .unwrap_or(false)
    }
    pub fn CreateApplyDefaultParagraph(&self) -> EditResult<u64> {
        self.CreateElement(crate::core::editing::editor::DefaultParagraphElementTag(
            self.dom.editor.DefaultParagraphSeparator(),
        ))
    }
}
