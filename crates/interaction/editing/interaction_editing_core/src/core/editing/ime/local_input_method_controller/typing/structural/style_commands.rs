//! StyleCommands leaves over the resident StructuralCommand and compiled CSS.
use super::*;
use crate::core::editing::commands::style_edit::{self, StyleEdit, StyleEditResult};
use cssom::editing_style::{
    ApplyStyleOperation as Op, ApplyStyleResult as Out, EditingStylePropertyValue,
};
impl StructuralCommand {
    pub fn CreateCommandStyle(
        &self,
        properties: Vec<(style_values::CSSPropertyID, EditingStylePropertyValue)>,
    ) -> EditResult<Option<NativeEditingStyle>> {
        match self.replacement_apply_style_query(Op::Create { properties })? {
            Out::Declaration(declaration) => Ok(Some(NativeEditingStyle::new(declaration))),
            Out::InvalidValue => Ok(None),
            _ => Err(EditingAborted),
        }
    }
    pub(crate) fn CommandStyleAtStart(&self, node: u64) -> EditResult<NativeEditingStyle> {
        match self.replacement_apply_style_query(Op::CommandStart {
            node_id: node,
            typing: self.CommandTypingStyle().map(|s| s.declaration),
        })? {
            Out::Declaration(declaration) => Ok(NativeEditingStyle::new(declaration)),
            _ => Err(EditingAborted),
        }
    }
    pub(crate) fn CommandStylePresent(
        &self,
        node: u64,
        desired: &NativeEditingStyle,
        include_typing: bool,
    ) -> EditResult<bool> {
        match self.replacement_apply_style_query(Op::CommandPresent {
            node_id: node,
            declaration: desired.declaration.clone(),
            typing: include_typing
                .then(|| self.CommandTypingStyle())
                .flatten()
                .map(|s| s.declaration),
        })? {
            Out::Bool(value) => Ok(value),
            _ => Err(EditingAborted),
        }
    }
    pub(crate) fn ToggleCommandList(
        &self,
        selected: NativeEditingStyle,
        property: style_values::CSSPropertyID,
        value: style_values::CSSValueID,
    ) -> EditResult<(NativeEditingStyle, bool)> {
        match self.replacement_apply_style_query(Op::ToggleList {
            declaration: selected.declaration,
            property,
            value,
        })? {
            Out::ToggledList {
                declaration,
                is_none,
            } => Ok((NativeEditingStyle::new(declaration), is_none)),
            _ => Err(EditingAborted),
        }
    }
    pub(crate) fn CommandTypingStyle(&self) -> Option<NativeEditingStyle> {
        self.dom
            .editor
            .TypingStyle()
            .map(|style| style.borrow().clone())
    }
    pub(crate) fn ShouldToggleStyleBasedOnStartOfSelection(&self) -> bool {
        self.dom
            .frame
            .upgrade()
            .and_then(|frame| frame.InteractionTextSettings())
            .is_some_and(|settings| {
                settings
                    .editing_behavior
                    .ShouldToggleStyleBasedOnStartOfSelection()
            })
    }
}
impl StructuralCommand {
    fn replacement_apply_style_query(&self, operation: Op) -> EditResult<Out> {
        self.dom
            .frame
            .upgrade()
            .ok_or(EditingAborted)?
            .ApplyEditingStyle(operation)
            .map_err(|_| EditingAborted)
    }
}
pub(crate) fn ExecuteStyle(
    host: &Host<'_, '_>,
    edit: StyleEdit,
    composite: &Rc<CompositeEditCommand<ImeTypingSelection>>,
) -> EditResult<StyleEditResult> {
    let context = Context(host, composite);
    let selection = host
        .Frame()
        .CreateVisibleSelection(host.Frame().Current())
        .ok_or(EditingAborted)?;
    let range = host
        .Range(&ImeTypingSelection(selection))
        .ok_or(EditingAborted)?;
    style_edit::ApplyEdit(
        &context,
        edit,
        &Position::new(range.start.node_id, range.start.offset),
        &Position::new(range.end.node_id, range.end.offset),
    )
}
