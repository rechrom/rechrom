//! ReplaceSelectionCommand's native live-DOM ports reuse the same elementary
//! commands, marker controller and CompositeEditCommand undo owner as editing.
#[allow(unused_imports)]
use crate::core::editing::position::{PositionDOM as _, PositionTree as _};
use super::*;
use crate::core::editing::commands::{
    replace_selection_command::{self as source, ReplaceSelectionOptions},
    selection_replacement::{FragmentInsertionContext, ReplacementText},
};
impl StructuralCommand<'_> {
    pub fn IsStyledInlineHTMLElement(&self, node: u64) -> EditResult<bool> {
        if self.NodeFacts(node).block {
            return Ok(false);
        }
        self.dom
            .frame
            .upgrade()
            .ok_or(EditingAborted)?
            .ElementIsStyledSpanOrHtmlEquivalent(node)
            .map_err(|_| EditingAborted)
    }
    pub(crate) fn LayoutCanHaveChildren(&self, node: u64) -> bool {
        self.dom.WithPositions(|ctx| ctx.LayoutCanHaveChildren(node)).unwrap_or(false)
    }
    pub fn InNoQuirksMode(&self) -> bool {
        self.dom
            .document
            .borrow()
            .GetDocument()
            .GetCompatibilityMode()
            == dom::persistent_document::CompatibilityMode::kNoQuirks
    }
    pub fn CharacterAtVisibleBoundary(&self, position: &Position<u64>, before: bool) -> u16 {
        // Whitespace normalization uses UChar. Smart replacement keeps UChar32.
        self.CharacterCodePointAtBoundary(position, before) as u16
    }
}
impl StructuralCommand<'_> {
    pub fn IsTabSpanElementTextNode(&self, node: u64) -> bool {
        if !PositionTree::IsText(self, &node) {
            return false;
        }
        let Some(parent) = PositionTree::Parent(self, &node) else {
            return false;
        };
        let candidate = self
            .dom
            .Read(parent, |d, n, _| {
                n.IsHTMLElement("span")
                    && n.Children().first().is_some_and(|first| {
                        d.Node(*first).Type() == DOMNodeType::kText
                            && d.CharacterDataUTF16Slice(*first).contains(&9)
                    })
            })
            .unwrap_or(false);
        if !candidate {
            return false;
        }
        self.UpdateStyleAndLayout();
        self.dom
            .Read(parent, |d, _, index| {
                d.ResolvedStyleFor(index)
                    .and_then(|s| s.ComputedStyle())
                    .is_some_and(|s| {
                        s.WhiteSpace() == layout_style::css::white_space::EWhiteSpace::kPre
                    })
            })
            .unwrap_or(false)
    }
    pub fn RemoveNodeAndPruneAncestors(&self, node: u64) -> EditResult {
        source::RemoveNodeAndPruneAncestors(self, node)
    }
    pub fn EndingAnchorNode(&self) -> Option<u64> {
        self.composite.EndingSelection().0.anchor.node_id
    }
    pub fn SetEndingReplacementSelection(&self, start: &Position<u64>, end: &Position<u64>) {
        let (Some(start), Some(end)) = (CommandDOM::Native(start), CommandDOM::Native(end)) else {
            return;
        };
        let selection = ImeTypingSelection(DOMSelection {
            anchor: start,
            focus: end,
            affinity: EditingTextAffinity::Downstream,
        });
        self.composite.SetEndingSelection(selection.clone());
        if foundation::RuntimeEnabledFeatures::EditingUseDomPositionApiEnabled() {
            self.composite.SetEndingDomSelection(selection);
        }
    }
}
/// Source command entry, sharing preparation and general/trivial execution.
pub(crate) fn ApplyReplacement(
    host: &Host<'_, '_>,
    fragment: u64,
    options: ReplaceSelectionOptions,
    input_type: InputType,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
) -> EditResult<ReplacementText> {
    let ctx = Context(host, command);
    let selection = host
        .Frame()
        .CreateVisibleSelection(host.Frame().Current())
        .ok_or(EditingAborted)?;
    let range = host
        .Range(&ImeTypingSelection(selection))
        .ok_or(EditingAborted)?;
    let start = Position::new(range.start.node_id, range.start.offset);
    let end = Position::new(range.end.node_id, range.end.offset);
    let root = ctx
        .RootEditable(*start.AnchorNode().ok_or(EditingAborted)?)
        .ok_or(EditingAborted)?;
    let target = FragmentInsertionContext {
        command: &ctx,
        start: &start,
        end: &end,
        options,
        input_type,
    };
    Replace(host, Some(fragment), root, &target)
}

/// Nested paragraph moves keep the command that performed the deletion.
pub(super) fn Replace(
    host: &Host<'_, '_>,
    fragment: Option<u64>,
    root: u64,
    target: &FragmentInsertionContext<'_>,
) -> EditResult<ReplacementText> {
    let engine = host.commands.dispatcher.SelectionReplacementEngine().ok_or(EditingAborted)?;
    let source = FragmentPreparationContext {
        host,
        ctx: target.command,
        fragment,
        root,
    };
    engine.Replace(&source, target)
}

/// Detached fragment operations never enter the composite command's undo log.
pub struct FragmentPreparationContext<'a, 'host, 'scope> {
    ctx: &'a StructuralCommand<'a>,
    host: &'a Host<'host, 'scope>,
    pub fragment: Option<u64>,
    pub root: u64,
}
impl FragmentPreparationContext<'_, '_, '_> {
    pub fn GetDocument(&self) -> &EditingDocument {
        &self.ctx.dom.editing
    }
    pub fn IsCurrent(&self) -> bool {
        self.ctx.dom.Alive() && self.GetDocument().IsConnected(&self.root)
    }
    pub fn IsRichlyEditable(&self, node: u64) -> bool {
        self.ctx.NodeFacts(node).richly_editable
    }
    pub fn IsNodeRendered(&self, node: u64) -> bool {
        let facts = self.ctx.NodeFacts(node);
        facts.has_layout && facts.visible
    }
    pub fn IsTableStructure(&self, node: u64) -> bool {
        self.ctx.NodeFacts(node).table_structure
    }
    pub fn HasBeforeTextInsertedListener(&self, root: u64) -> bool {
        self.host
            .commands
            .dispatcher
            .HasAttributeEventListener(root, "webkitBeforeTextInserted")
    }
    pub fn BeforeTextInserted<'t>(
        &self,
        root: u64,
        text: &'t [u16],
    ) -> EditResult<std::borrow::Cow<'t, [u16]>> {
        let Some((id, _)) = self.GetDocument().EnclosingTextControl(root) else {
            return Ok(std::borrow::Cow::Borrowed(text));
        };
        let frame = self.host.commands.dispatcher;
        let control = crate::core::editing::control_insertion::ControlValue::Read(frame, id)
            .ok_or(EditingAborted)?;
        let filtered = control.Filter(frame, text, |kind| {
            self.GetDocument().UpdateStyleAndLayout();
            let selection = self.host.Frame().Current()?;
            self.ctx.dom.WithPositions(|ctx| {
                let (range, _) = ctx.SelectionRangeWithDirection(selection)?;
                Some(kind.RenderedLength(ctx, range))
            })?
        }).ok_or(EditingAborted)?;
        self.ctx.dom.Alive().then_some(filtered).ok_or(EditingAborted)
    }
    pub fn CreateFragmentFromText(&self, text: &[u16]) -> EditResult<u64> {
        self.host
            .commands
            .dispatcher
            .CreatePasteTextFragment(text)
            .map(|f| f.root.Id())
            .map_err(|_| EditingAborted)
    }
    pub fn TestRenderingText(&self, holder: u64) -> EditResult<Vec<u16>> {
        self.ctx.dom.WithPositions(|ctx| ctx.TestRenderingText(holder))
            .flatten().ok_or(EditingAborted)
    }
}

impl StructuralCommand<'_> {
    pub fn IsTextControlPlaceholderBreak(&self, node: u64) -> bool {
        self.dom
            .Read(node, |d, _, i| d.TextControlIsPlaceholderBreak(i))
            .unwrap_or(false)
    }
    pub fn IsInTextControl(&self, node: u64) -> bool {
        self.dom
            .Read(node, |d, _, i| {
                let mut node = Some(i);
                while let Some(i) = node {
                    if d.Node(i).IsHTMLElement("textarea")
                        || d.InputType(i).is_some_and(
                            dom::persistent_document::DOMInputType::IsTextFieldInputType,
                        )
                    {
                        return true;
                    }
                    node = d.Node(i).Parent().or_else(|| d.OwnerShadowHost(i));
                }
                false
            })
            .unwrap_or(false)
    }
    pub fn IsPasswordField(&self, position: &Position<u64>) -> bool {
        position.AnchorNode().is_some_and(|node| {
            self.dom
                .Read(*node, |d, _, i| {
                    let mut node = Some(i);
                    while let Some(i) = node {
                        if d.InputType(i) == Some(dom::persistent_document::DOMInputType::kPassword)
                        {
                            return true;
                        }
                        node = d.Node(i).Parent().or_else(|| d.OwnerShadowHost(i));
                    }
                    false
                })
                .unwrap_or(false)
        })
    }
    pub(crate) fn WrapReplacementContentsInDummySpan(&self, node: u64) -> EditResult<u64> {
        self.Apply(Rc::new(crate::core::editing::commands::simple_edit_commands::WrapContentsInDummySpanCommand::new(self.dom.editing.clone(),node)))?;
        self.ChildAt(&node, 0).ok_or(EditingAborted)
    }
    pub(crate) fn HasLinkHref(&self, node: u64) -> bool {
        self.dom
            .Read(node, |_, n, _| n.FindAttribute("href").is_some())
            .unwrap_or(false)
    }
    pub fn EditingUseDomPositionApi(&self) -> bool {
        foundation::RuntimeEnabledFeatures::EditingUseDomPositionApiEnabled()
    }
    pub fn RawLineBreakExists(&self, p: &Position<u64>) -> bool {
        !p.IsNull() && self.dom.WithPositions(|ctx| {
            crate::core::editing::visible_units_commands::LineBreakExistsAtPosition(ctx, p)
        }).unwrap_or(false)
    }
    pub(crate) fn TabSpanCheckSibling(&self) -> bool {
        true
    } // Pinned source runtime feature: stable.
    pub fn RemoveCollapsedPlaceholderGate(&self) -> bool {
        foundation::RuntimeEnabledFeatures::RemoveCollapsedPlaceholderForContentEditableEnabled()
    }
    pub fn CreateTextControlPlaceholderBreak(&self, _root: u64) -> EditResult<u64> {
        let br = self.CreateElement("br")?;
        self.Apply(Rc::new(SetNodeAttributeCommand::new(
            self.dom.editing.clone(),
            br,
            QualifiedName::new(
                Default::default(),
                foundation::AtomicString::from_str("id"),
                Default::default(),
            ),
            Some(CommandAttributeValue::Text(Rc::from(
                "placeholder-break".encode_utf16().collect::<Vec<_>>(),
            ))),
        )))?;
        Ok(br)
    }
}

impl StructuralCommand<'_> {
    pub fn CharacterCodePointAtBoundary(&self, p: &Position<u64>, before: bool) -> u32 {
        if p.IsNull() {
            return 0;
        }
        self.dom.WithPositions(|ctx| ctx.CharacterCodePointAtVisibleBoundary(p, before))
            .unwrap_or(0)
    }
    pub fn SmartReplaceUsesMacCharacterSets(&self) -> bool {
        self.dom.frame.upgrade().is_some_and(|frame| frame.SmartReplaceUsesMacCharacterSets())
    }
}
impl StructuralCommand<'_> {
    pub fn IsHTMLElement(&self, node: u64) -> bool {
        self.dom
            .Read(node, |_, n, _| {
                n.Type() == DOMNodeType::kElement && n.Namespace() == dom::DOMNamespace::kHTML
            })
            .unwrap_or(false)
    }
    pub fn HasLocalName(&self, node: u64, name: &str) -> bool {
        self.dom
            .Read(node, |_, n, _| {
                n.Type() == DOMNodeType::kElement && n.Name() == name
            })
            .unwrap_or(false)
    }
    pub fn IsSVGStyleElement(&self, node: u64) -> bool {
        self.dom
            .Read(node, |_, n, _| {
                n.Namespace() == dom::DOMNamespace::kSVG && n.Name() == "style"
            })
            .unwrap_or(false)
    }
    pub fn NodeHasVisibleLayoutText(&self, node: u64) -> bool {
        self.dom.WithPositions(|ctx| ctx.NodeHasVisibleLayoutText(node)).unwrap_or(false)
    }
}
impl StructuralCommand<'_> {
    pub fn ListItemNumber(&self, node: u64) -> Option<i32> {
        self.dom.WithPositions(|ctx| ctx.ListItemNumber(node))?
    }
    pub fn SetListStart(&self, node: u64, number: i32) -> EditResult {
        self.Apply(Rc::new(SetNodeAttributeCommand::new(
            self.dom.editing.clone(),
            node,
            QualifiedName::new(
                Default::default(),
                foundation::AtomicString::from_str("start"),
                Default::default(),
            ),
            Some(CommandAttributeValue::Text(Rc::from(
                number.to_string().encode_utf16().collect::<Vec<_>>(),
            ))),
        )))
    }
    pub fn BlockPlaceholderFacts(
        &self,
        node: u64,
    ) -> crate::core::editing::commands::paragraph_break::BlockPlaceholderFacts
    {
        self.dom.WithPositions(|ctx| ctx.BlockPlaceholderFacts(node)).unwrap_or_default()
    }
    pub fn MoveByGrapheme(&self, p: &Position<u64>, forward: bool) -> Position<u64> {
        use crate::core::editing::position_iterator::{NextGraphemePosition, PreviousGraphemePosition};
        if p.IsNull() {
            return Position::default();
        }
        self.dom.WithPositions(|ctx| {
            if forward {
                NextGraphemePosition(ctx, p)
            } else {
                PreviousGraphemePosition(ctx, p)
            }
        }).unwrap_or_default()
    }
}
