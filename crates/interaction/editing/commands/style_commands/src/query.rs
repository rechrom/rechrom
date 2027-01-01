//! Computed state, text direction and values (style_commands.cc:399-697).
use super::StyleCommandContext;
use cssom::editing_style::{
    ApplyStyleOperation as Op, ApplyStyleResult as Out, EditingStylePropertyValue,
};
use interaction_editing_core::core::editing::commands::{
    command::{EditingCommandType as C, EditingTriState as T},
    local_editor_commands::editor_command_queries::CommandQuery,
    paragraph_editing_context::{EditResult, EditingAborted},
};
use style_values::{CSSPropertyID as P, CSSValueID as V};

impl StyleCommandContext<'_> {
    fn Typing(&self) -> Option<cssom::CSSInlineStyle> {
        self.dispatch
            .EditingOwners()
            .ime_typing
            .editor
            .TypingStyle()
            .map(|style| style.borrow().declaration.clone())
    }
    fn Apply(&self, operation: Op) -> EditResult<Out> {
        self.dispatch
            .FrameSelection()
            .ApplyEditingStyle(operation)
            .map_err(|_| EditingAborted)
    }
    fn ShouldStyleWithCss(&self) -> bool {
        self.dispatch
            .EditingOwners()
            .ime_typing
            .editor
            .ShouldStyleWithCss()
    }
    fn ToggleBasedOnStart(&self) -> bool {
        self.dispatch
            .FrameSelection()
            .InteractionTextSettings()
            .is_some_and(|s| {
                s.editing_behavior
                    .ShouldToggleStyleBasedOnStartOfSelection()
            })
    }
    fn IsText(&self, node: u64) -> bool {
        let owner = self.dispatch.Document().borrow();
        let d = owner.GetDocument();
        d.FindNodeById(node)
            .is_some_and(|i| d.Node(i).Type() == dom::DOMNodeType::kText)
    }
    fn IsStyledElement(&self, node: u64) -> bool {
        let owner = self.dispatch.Document().borrow();
        let d = owner.GetDocument();
        d.FindNodeById(node).is_some_and(|i| {
            d.Node(i).Type() == dom::DOMNodeType::kElement && d.ResolvedStyleFor(i).is_some()
        })
    }
    fn IsBlock(&self, node: u64) -> bool {
        let frame = self.dispatch.FrameSelection();
        frame
            .SelectionView()
            .WithEditingPositions(frame.DocumentOwner(), |ctx| ctx.IsEnclosingBlock(&node))
            .unwrap_or(false)
    }
    fn Present(&self, node: u64, property: P, value: V, typing: bool) -> EditResult<bool> {
        let Out::Declaration(declaration) = self.Apply(Op::Create {
            properties: vec![(property, EditingStylePropertyValue::Identifier(value))],
        })?
        else {
            return Err(EditingAborted);
        };
        match self.Apply(Op::CommandPresent {
            node_id: node,
            declaration,
            typing: typing.then(|| self.Typing()).flatten(),
        })? {
            Out::Bool(value) => Ok(value),
            _ => Err(EditingAborted),
        }
    }
    fn Value(&self, node: u64, property: P) -> EditResult<String> {
        match self.Apply(Op::CommandValue {
            node_id: node,
            property,
            typing: self.Typing(),
        })? {
            Out::Text(value) => Ok(value),
            _ => Err(EditingAborted),
        }
    }
    fn Bidi(&self, node: u64) -> EditResult<(V, Option<foundation::TextDirection>)> {
        match self.Apply(Op::Bidi { node_id: node })? {
            Out::Bidi {
                unicode_bidi,
                direction,
            } => Ok((unicode_bidi, direction)),
            _ => Err(EditingAborted),
        }
    }
    fn TypingDirection(&self) -> EditResult<Option<Option<foundation::TextDirection>>> {
        let Some(declaration) = self.Typing() else {
            return Ok(None);
        };
        match self.Apply(Op::StyleDirection { declaration })? {
            Out::Direction(value) => Ok(value),
            _ => Err(EditingAborted),
        }
    }
}

fn StateStyle(c: &StyleCommandContext<'_>, property: P, value: V) -> EditResult<T> {
    if CommandQuery(c.dispatch).HasActiveEditContext() {
        return Ok(T::kFalse);
    }
    let Some((start, end, caret)) = CommandQuery(c.dispatch).Selection() else {
        return Ok(T::kFalse);
    };
    if caret || c.ToggleBasedOnStart() {
        return Ok(if c.Present(start, property, value, true)? {
            T::kTrue
        } else {
            T::kFalse
        });
    }
    let mut state = None;
    let mut node = Some(start);
    while let Some(current) = node {
        if CommandQuery(c.dispatch).HasEditableLayout(current) {
            let present = c.Present(current, property, value, false)?;
            match state {
                None => state = Some(present),
                Some(previous) if previous != present && c.IsText(current) => return Ok(T::kMixed),
                _ => {}
            }
        }
        if current == end {
            break;
        }
        node = CommandQuery(c.dispatch).NextNode(current);
    }
    Ok(if state == Some(true) {
        T::kTrue
    } else {
        T::kFalse
    })
}
fn TextDirection(
    c: &StyleCommandContext<'_>,
) -> EditResult<(Option<foundation::TextDirection>, bool)> {
    let Some((start, end, caret)) = CommandQuery(c.dispatch).Selection() else {
        return Ok((None, true));
    };
    if !caret {
        let mut node = Some(start);
        while let Some(current) = node {
            if c.IsStyledElement(current)
                && matches!(
                    c.Bidi(current)?.0,
                    V::kEmbed
                        | V::kBidiOverride
                        | V::kWebkitIsolate
                        | V::kWebkitIsolateOverride
                        | V::kWebkitPlaintext
                        | V::kIsolate
                        | V::kIsolateOverride
                        | V::kPlaintext
                )
            {
                return Ok((None, true));
            }
            if current == end {
                break;
            }
            node = CommandQuery(c.dispatch).NextNode(current);
        }
    } else if let Some(direction) = c.TypingDirection()? {
        return Ok((direction, false));
    }
    let mut found = None;
    let mut node = Some(start);
    while let Some(current) = node {
        if c.IsBlock(current) {
            break;
        }
        if c.IsStyledElement(current) {
            let (bidi, direction) = c.Bidi(current)?;
            if bidi == V::kBidiOverride {
                return Ok((None, true));
            }
            if bidi != V::kNormal {
                if let Some(direction) = direction {
                    if found.is_some() {
                        return Ok((None, true));
                    }
                    if !caret {
                        let mut runner = CommandQuery(c.dispatch).Parent(end);
                        while runner.is_some_and(|runner| runner != current) {
                            runner =
                                runner.and_then(|runner| CommandQuery(c.dispatch).Parent(runner));
                        }
                        if runner.is_none() {
                            return Ok((None, true));
                        }
                    }
                    found = Some(direction);
                }
            }
        }
        node = CommandQuery(c.dispatch).Parent(current);
    }
    Ok((found, false))
}
pub(super) fn State(c: &StyleCommandContext<'_>) -> EditResult<T> {
    let (property, value) = match c.Command() {
        C::Bold | C::ToggleBold => (P::kFontWeight, V::kBold),
        C::Italic | C::ToggleItalic => (P::kFontStyle, V::kItalic),
        C::Subscript => (P::kVerticalAlign, V::kSub),
        C::Superscript => (P::kVerticalAlign, V::kSuper),
        C::ToggleUnderline | C::Underline => (P::kWebkitTextDecorationsInEffect, V::kUnderline),
        C::Strikethrough => (P::kWebkitTextDecorationsInEffect, V::kLineThrough),
        C::JustifyCenter => (P::kTextAlign, V::kCenter),
        C::JustifyFull => (P::kTextAlign, V::kJustify),
        C::JustifyLeft => (P::kTextAlign, V::kLeft),
        C::JustifyRight => (P::kTextAlign, V::kRight),
        C::StyleWithCss => {
            return Ok(
                if !CommandQuery(c.dispatch).HasActiveEditContext() && c.ShouldStyleWithCss() {
                    T::kTrue
                } else {
                    T::kFalse
                },
            );
        }
        C::MakeTextWritingDirectionLeftToRight
        | C::MakeTextWritingDirectionNatural
        | C::MakeTextWritingDirectionRightToLeft => {
            let desired = match c.Command() {
                C::MakeTextWritingDirectionLeftToRight => Some(foundation::TextDirection::kLtr),
                C::MakeTextWritingDirectionRightToLeft => Some(foundation::TextDirection::kRtl),
                _ => None,
            };
            return if CommandQuery(c.dispatch).HasActiveEditContext() {
                Ok(T::kFalse)
            } else {
                TextDirection(c).map(|(actual, nested)| {
                    if actual == desired && !nested {
                        T::kTrue
                    } else {
                        T::kFalse
                    }
                })
            };
        }
        _ => return Err(EditingAborted),
    };
    StateStyle(c, property, value)
}

pub(super) fn Value(c: &StyleCommandContext<'_>) -> EditResult<String> {
    let property = match c.Command() {
        C::BackColor => P::kBackgroundColor,
        C::ForeColor => P::kColor,
        C::FontName => P::kFontFamily,
        C::FontSize => P::kFontSize,
        C::FontSizeDelta => P::kInternalFontSizeDelta,
        C::AlignJustified
        | C::AlignLeft
        | C::AlignRight
        | C::JustifyCenter
        | C::JustifyFull
        | C::JustifyLeft
        | C::JustifyNone
        | C::JustifyRight
        | C::AlignCenter => P::kTextAlign,
        _ => return Err(EditingAborted),
    };
    if CommandQuery(c.dispatch).HasActiveEditContext() {
        return Ok(String::new());
    }
    let Some((start, _, _)) = CommandQuery(c.dispatch).Selection() else {
        return Ok(String::new());
    };
    let value = c.Value(start, property)?;
    if property == P::kTextAlign && matches!(value.as_str(), "start" | "end") {
        let ltr = c.Value(start, P::kDirection)? != "rtl";
        return Ok(if (value == "start") == ltr {
            "left"
        } else {
            "right"
        }
        .into());
    }
    Ok(value)
}
