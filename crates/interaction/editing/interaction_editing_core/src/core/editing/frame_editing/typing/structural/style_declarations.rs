// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/editing/commands/apply_style_command.cc:125-240,354-674,1085-1317.
//! Style owns CSS values. The active edit retains the original HTML tags
//! and checks each result where it crosses the frame's CSSOM boundary.
use super::*;
use crate::core::editing::commands::apply_style_command::{StyleChange, StyleConflict};
use cssom::editing_style::{
    ApplyStyleExtraction as Extraction, ApplyStyleOperation as Op, ApplyStyleResult as Out,
};
use cssom::CSSInlineStyle;
use foundation::TextDirection;
use style_values::{CSSPropertyID, CSSValueID};

fn WithDeclaration(style: &NativeEditingStyle, declaration: CSSInlineStyle) -> NativeEditingStyle {
    NativeEditingStyle {
        declaration,
        original_html_equivalent_tags: style.original_html_equivalent_tags.clone(),
    }
}

impl StructuralCommand<'_> {
    pub(super) fn ApplyDeclarationQuery(&self, operation: Op) -> EditResult<Out> {
        self.dom
            .frame
            .upgrade()
            .ok_or(EditingAborted)?
            .ApplyEditingStyle(operation)
            .map_err(|_| EditingAborted)
    }

    fn Declaration(&self, operation: Op) -> EditResult<CSSInlineStyle> {
        match self.ApplyDeclarationQuery(operation)? {
            Out::Declaration(declaration) => Ok(declaration),
            _ => Err(EditingAborted),
        }
    }

    pub fn EmptyStyle(&self) -> EditResult<NativeEditingStyle> {
        self.Declaration(Op::Empty).map(NativeEditingStyle::new)
    }

    pub fn InlineStyleForApply(&self, node: u64) -> EditResult<NativeEditingStyle> {
        match self.InlineStyle(node)? {
            Some(declaration) => Ok(NativeEditingStyle::new(declaration)),
            None => self.EmptyStyle(),
        }
    }

    pub fn StylePropertyCount(&self, style: &NativeEditingStyle) -> EditResult<usize> {
        match self.ApplyDeclarationQuery(Op::Count {
            declaration: style.declaration.clone(),
        })? {
            Out::Count(count) => Ok(count),
            _ => Err(EditingAborted),
        }
    }

    fn SplitDeclaration(
        &self,
        style: &NativeEditingStyle,
        kind: Extraction,
    ) -> EditResult<(CSSInlineStyle, CSSInlineStyle)> {
        match self.ApplyDeclarationQuery(Op::Extract {
            declaration: style.declaration.clone(),
            kind,
        })? {
            Out::Extract {
                extracted,
                remaining,
            } => Ok((extracted, remaining)),
            _ => Err(EditingAborted),
        }
    }

    /// The caller continues with the inline properties in the same style.
    pub fn ExtractBlockStyle(
        &self,
        style: &mut NativeEditingStyle,
    ) -> EditResult<NativeEditingStyle> {
        let (block, inline) = self.SplitDeclaration(style, Extraction::Block)?;
        style.declaration = inline;
        Ok(WithDeclaration(style, block))
    }

    pub fn SplitDirectionStyle(
        &self,
        style: &NativeEditingStyle,
    ) -> EditResult<(NativeEditingStyle, NativeEditingStyle)> {
        let (direction, rest) = self.SplitDeclaration(style, Extraction::Direction)?;
        Ok((
            WithDeclaration(style, direction),
            WithDeclaration(style, rest),
        ))
    }

    pub fn WithoutContainerStyle(
        &self,
        style: &NativeEditingStyle,
    ) -> EditResult<NativeEditingStyle> {
        let (_, remaining) = self.SplitDeclaration(style, Extraction::Container)?;
        Ok(WithDeclaration(style, remaining))
    }

    pub fn MergeStyleInto(
        &self,
        base: &mut NativeEditingStyle,
        overriding: NativeEditingStyle,
    ) -> EditResult {
        base.declaration = self.Declaration(Op::Merge {
            base: base.declaration.clone(),
            overriding: overriding.declaration,
        })?;
        for (p, v, tag) in overriding.original_html_equivalent_tags {
            base.RecordOriginalHtmlEquivalentTag(p, v, tag);
        }
        Ok(())
    }

    pub fn RemoveStyleProperties(
        &self,
        mut style: NativeEditingStyle,
        properties: Vec<CSSPropertyID>,
    ) -> EditResult<NativeEditingStyle> {
        style.declaration = self.Declaration(Op::RemoveProperties {
            declaration: style.declaration,
            properties,
        })?;
        Ok(style)
    }

    pub fn RemovePresentStyle(
        &self,
        mut style: NativeEditingStyle,
        present: &NativeEditingStyle,
    ) -> EditResult<NativeEditingStyle> {
        style.declaration = self.Declaration(Op::RemovePresentProperties {
            declaration: style.declaration,
            present: present.declaration.clone(),
        })?;
        Ok(style)
    }

    pub fn StyleConflicts(
        &self,
        node: u64,
        style: &NativeEditingStyle,
        matching: bool,
        extract: bool,
    ) -> EditResult<StyleConflict> {
        let Out::Conflict(conflict) = self.ApplyDeclarationQuery(Op::Conflicts {
            node_id: node,
            declaration: style.declaration.clone(),
            matching,
            extract,
            preserve_direction: extract,
        })?
        else {
            return Err(EditingAborted);
        };
        Ok(StyleConflict {
            implicit_element: conflict.implicit_element,
            attributes: conflict.attributes,
            properties: conflict.properties,
            extracted: WithDeclaration(style, conflict.extracted),
        })
    }

    pub fn StylePresent(&self, node: u64, style: &NativeEditingStyle) -> EditResult<bool> {
        match self.ApplyDeclarationQuery(Op::Present {
            node_id: node,
            declaration: style.declaration.clone(),
        })? {
            Out::Bool(present) => Ok(present),
            _ => Err(EditingAborted),
        }
    }

    pub fn ResolveStyleChange(
        &self,
        node: u64,
        style: &NativeEditingStyle,
    ) -> EditResult<StyleChange> {
        let Out::Change(change) = self.ApplyDeclarationQuery(Op::Change {
            node_id: node,
            declaration: style.declaration.clone(),
            originals: style.original_html_equivalent_tags.clone(),
            css: self.dom.editor.ShouldStyleWithCss(),
        })?
        else {
            return Err(EditingAborted);
        };
        Ok(StyleChange {
            style: WithDeclaration(style, change.declaration),
            tags: change.tags,
            font_attributes: change.font_attributes,
        })
    }

    pub fn TakeFontSizeDelta(&self, style: &mut NativeEditingStyle) -> EditResult<f32> {
        let Out::FontDelta { delta, declaration } = self.ApplyDeclarationQuery(Op::FontDelta {
            declaration: style.declaration.clone(),
        })?
        else {
            return Err(EditingAborted);
        };
        style.declaration = declaration;
        Ok(delta)
    }

    pub fn ComputedFontSize(&self, node: u64) -> EditResult<f32> {
        match self.ApplyDeclarationQuery(Op::FontSize { node_id: node })? {
            Out::Number(size) => Ok(size),
            _ => Err(EditingAborted),
        }
    }

    pub fn WithFontSize(
        &self,
        mut style: NativeEditingStyle,
        pixels: f32,
    ) -> EditResult<NativeEditingStyle> {
        style.declaration = self.Declaration(Op::SetFontSize {
            declaration: style.declaration,
            pixels,
        })?;
        Ok(style)
    }

    pub fn ComputedBidi(&self, node: u64) -> EditResult<(CSSValueID, Option<TextDirection>)> {
        match self.ApplyDeclarationQuery(Op::Bidi { node_id: node })? {
            Out::Bidi {
                unicode_bidi,
                direction,
            } => Ok((unicode_bidi, direction)),
            _ => Err(EditingAborted),
        }
    }

    pub fn StyleDirection(
        &self,
        style: &NativeEditingStyle,
    ) -> EditResult<Option<Option<TextDirection>>> {
        match self.ApplyDeclarationQuery(Op::StyleDirection {
            declaration: style.declaration.clone(),
        })? {
            Out::Direction(direction) => Ok(direction),
            _ => Err(EditingAborted),
        }
    }

    pub fn WithNormalBidi(&self, mut style: NativeEditingStyle) -> EditResult<NativeEditingStyle> {
        style.declaration = self.Declaration(Op::NormalBidi {
            declaration: style.declaration,
        })?;
        Ok(style)
    }
}
