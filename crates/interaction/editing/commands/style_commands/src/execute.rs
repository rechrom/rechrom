// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Resolve CSS properties and toggle policies (style_commands.cc:103-398).
use super::{EditorCommandError, StyleCommandContext};
use cssom::editing_style::EditingStylePropertyValue::{Identifier as Id, LegacyFontSize, Text};
use interaction_editing_core::core::editing::commands::{
    command::EditingCommandType as C,
    style_edit::StyleEdit::{Paragraph, Set, Toggle, ToggleDecoration},
};
use interaction_event_dispatch::core::events::input_event::InputType as I;
use style_values::{CSSPropertyID as P, CSSValueID as V};

pub(super) fn Execute(
    ctx: &StyleCommandContext<'_>,
    value: &str,
) -> Result<bool, EditorCommandError> {
    let command = ctx.Command();
    let (edit, input) = match command {
        C::StyleWithCss | C::UseCss => {
            // UseCSS has the inverse polarity of StyleWithCSS.
            let enabled = (command == C::UseCss) == value.eq_ignore_ascii_case("false");
            ctx.dispatch
                .EditingOwners()
                .ime_typing
                .editor
                .SetShouldStyleWithCss(enabled);
            return Ok(true);
        }
        C::BackColor | C::HiliteColor => (
            Set(vec![(P::kBackgroundColor, Text(value.into()))]),
            I::kNone,
        ),
        C::ForeColor => (Set(vec![(P::kColor, Text(value.into()))]), I::kNone),
        C::FontName => (Set(vec![(P::kFontFamily, Text(value.into()))]), I::kNone),
        C::FontSize => (
            Set(vec![(P::kFontSize, LegacyFontSize(value.into()))]),
            I::kNone,
        ),
        C::FontSizeDelta => (
            Set(vec![(P::kInternalFontSizeDelta, Text(value.into()))]),
            I::kNone,
        ),
        C::Unscript => (Set(vec![(P::kVerticalAlign, Id(V::kBaseline))]), I::kNone),
        C::MakeTextWritingDirectionLeftToRight | C::MakeTextWritingDirectionRightToLeft => {
            let direction = if command == C::MakeTextWritingDirectionLeftToRight {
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
        C::MakeTextWritingDirectionNatural => (
            Set(vec![(P::kUnicodeBidi, Id(V::kNormal))]),
            I::kFormatSetBlockTextDirection,
        ),
        C::Bold | C::ToggleBold => (
            Toggle {
                property: P::kFontWeight,
                off: V::kNormal,
                on: V::kBold,
            },
            I::kFormatBold,
        ),
        C::Italic | C::ToggleItalic => (
            Toggle {
                property: P::kFontStyle,
                off: V::kNormal,
                on: V::kItalic,
            },
            I::kFormatItalic,
        ),
        C::Subscript => (
            Toggle {
                property: P::kVerticalAlign,
                off: V::kBaseline,
                on: V::kSub,
            },
            I::kFormatSubscript,
        ),
        C::Superscript => (
            Toggle {
                property: P::kVerticalAlign,
                off: V::kBaseline,
                on: V::kSuper,
            },
            I::kFormatSuperscript,
        ),
        C::ToggleUnderline | C::Underline => (ToggleDecoration(V::kUnderline), I::kFormatUnderline),
        C::Strikethrough => (ToggleDecoration(V::kLineThrough), I::kFormatStrikeThrough),
        // editor_command.cc:303-321,737-771. These always format a paragraph,
        // including when the selection is collapsed.
        C::JustifyCenter | C::AlignCenter => (
            Paragraph(P::kTextAlign, V::kCenter),
            I::kFormatJustifyCenter,
        ),
        C::AlignJustified | C::JustifyFull => {
            (Paragraph(P::kTextAlign, V::kJustify), I::kFormatJustifyFull)
        }
        C::AlignLeft | C::JustifyLeft | C::JustifyNone => {
            (Paragraph(P::kTextAlign, V::kLeft), I::kFormatJustifyLeft)
        }
        C::AlignRight | C::JustifyRight => {
            (Paragraph(P::kTextAlign, V::kRight), I::kFormatJustifyRight)
        }
        _ => return Ok(false),
    };
    ctx.dispatch
        .ApplyStyleEdit(edit, input)
        .map_err(EditorCommandError::RequiredPort)
}
