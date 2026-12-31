// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Resolve CSS properties and toggle policies (style_commands.cc:103-398).
use super::{EditorCommandError, StyleCommandContext};
use cssom::editing_style::EditingStylePropertyValue::{Identifier as Id, LegacyFontSize, Text};
use interaction_editing_core::core::editing::commands::{
    editor_command_table::ExecuteFunction::*,
    style_edit::StyleEdit::{Paragraph, Set, Toggle, ToggleDecoration},
};
use interaction_event_dispatch::core::events::input_event::InputType as I;
use style_values::{CSSPropertyID as P, CSSValueID as V};

pub(super) fn Execute(
    ctx: &StyleCommandContext<'_>,
    value: &str,
) -> Result<bool, EditorCommandError> {
    let command = ctx.descriptor.execute;
    let (edit, input) = match command {
        StyleCommands_ExecuteStyleWithCss | StyleCommands_ExecuteUseCss => {
            // UseCSS has the inverse polarity of StyleWithCSS.
            let enabled =
                (command == StyleCommands_ExecuteUseCss) == value.eq_ignore_ascii_case("false");
            ctx.dispatch
                .EditingOwners()
                .ime_typing
                .editor
                .SetShouldStyleWithCss(enabled);
            return Ok(true);
        }
        StyleCommands_ExecuteBackColor => (
            Set(vec![(P::kBackgroundColor, Text(value.into()))]),
            I::kNone,
        ),
        StyleCommands_ExecuteForeColor => (Set(vec![(P::kColor, Text(value.into()))]), I::kNone),
        StyleCommands_ExecuteFontName => {
            (Set(vec![(P::kFontFamily, Text(value.into()))]), I::kNone)
        }
        StyleCommands_ExecuteFontSize => (
            Set(vec![(P::kFontSize, LegacyFontSize(value.into()))]),
            I::kNone,
        ),
        StyleCommands_ExecuteFontSizeDelta => (
            Set(vec![(P::kInternalFontSizeDelta, Text(value.into()))]),
            I::kNone,
        ),
        StyleCommands_ExecuteUnscript => {
            (Set(vec![(P::kVerticalAlign, Id(V::kBaseline))]), I::kNone)
        }
        StyleCommands_ExecuteMakeTextWritingDirectionLeftToRight
        | StyleCommands_ExecuteMakeTextWritingDirectionRightToLeft => {
            let direction = if command == StyleCommands_ExecuteMakeTextWritingDirectionLeftToRight {
                V::kLtr
            } else {
                V::kRtl
            };
            (
                Set(vec![
                    (P::kUnicodeBidi, Id(V::kIsolate)),
                    (P::kDirection, Id(direction)),
                ]),
                I::kFormatSetBlockTextDirection,
            )
        }
        StyleCommands_ExecuteMakeTextWritingDirectionNatural => (
            Set(vec![(P::kUnicodeBidi, Id(V::kNormal))]),
            I::kFormatSetBlockTextDirection,
        ),
        StyleCommands_ExecuteToggleBold => (
            Toggle {
                property: P::kFontWeight,
                off: V::kNormal,
                on: V::kBold,
            },
            I::kFormatBold,
        ),
        StyleCommands_ExecuteToggleItalic => (
            Toggle {
                property: P::kFontStyle,
                off: V::kNormal,
                on: V::kItalic,
            },
            I::kFormatItalic,
        ),
        StyleCommands_ExecuteSubscript => (
            Toggle {
                property: P::kVerticalAlign,
                off: V::kBaseline,
                on: V::kSub,
            },
            I::kFormatSubscript,
        ),
        StyleCommands_ExecuteSuperscript => (
            Toggle {
                property: P::kVerticalAlign,
                off: V::kBaseline,
                on: V::kSuper,
            },
            I::kFormatSuperscript,
        ),
        StyleCommands_ExecuteUnderline => (ToggleDecoration(V::kUnderline), I::kFormatUnderline),
        StyleCommands_ExecuteStrikethrough => {
            (ToggleDecoration(V::kLineThrough), I::kFormatStrikeThrough)
        }
        // editor_command.cc:303-321,737-771. These always format a paragraph,
        // including when the selection is collapsed.
        ExecuteJustifyCenter => (
            Paragraph(P::kTextAlign, V::kCenter),
            I::kFormatJustifyCenter,
        ),
        ExecuteJustifyFull => (Paragraph(P::kTextAlign, V::kJustify), I::kFormatJustifyFull),
        ExecuteJustifyLeft => (Paragraph(P::kTextAlign, V::kLeft), I::kFormatJustifyLeft),
        ExecuteJustifyRight => (Paragraph(P::kTextAlign, V::kRight), I::kFormatJustifyRight),
        _ => return Ok(false),
    };
    ctx.dispatch
        .ApplyStyleEdit(edit, input)
        .map_err(EditorCommandError::RequiredPort)
}
