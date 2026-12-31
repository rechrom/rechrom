// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! styled_markup_serializer.cc, pinned 6c1d401fcca5. Traversal borrows native
//! DOM/flat-tree identities. Style algebra is performed by the Style owner.
use super::{
    markup_accumulator::{MarkupDocument, MarkupNodeKind},
    styled_markup_accumulator::{CreateMarkupOptions, StyledMarkupAccumulator, TextOffset},
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkupTree {
    DOM,
    Flat,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct SerializationNodeFacts {
    pub has_layout_object: bool,
    pub is_html_element: bool,
    pub enclosing_block: bool,
    pub can_have_children_for_editing: bool,
    pub selectable: bool,
    pub display_contents: bool,
    pub preserve_breaks: bool,
    pub user_agent_shadow_host: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerializationError {
    InvalidRange,
    MissingStyle,
    MissingLayout,
    UnsupportedResource,
}
/// Geometry preparation uses the existing VisiblePosition/paragraph owner.
/// These are range-local facts; no fragment or document tree is materialized.
pub struct MarkupRange<N> {
    pub first_node: Option<N>,
    pub past_end: Option<N>,
    pub start: Option<TextOffset<N>>,
    pub end: Option<TextOffset<N>>,
    pub highest_node_to_serialize: Option<N>,
    pub fully_selected_root: Option<N>,
    pub interchange_newline_at_start: bool,
    pub interchange_newline_at_end: bool,
    pub first_node_after_start_newline: Option<N>,
    pub only_interchange_newline: bool,
}
/// StyledMarkupSerializer's layout and style reads for the nodes of
/// `GetDocument()`. DOM and flat-tree traversal read that Document directly
/// (`MarkupDocument`); only rendered text, LayoutObject facts and the Style
/// owner's EditingStyle algebra stay behind this interface.
pub trait StyledMarkupDocument {
    type Style: Clone;
    fn GetDocument(&self) -> &dom::Document;
    fn Facts(&self, node: usize) -> SerializationNodeFacts;
    fn RenderedText(
        &self,
        node: usize,
        start: usize,
        end: usize,
        ignore_css_text_transforms: bool,
    ) -> Result<Vec<u16>, SerializationError>;
    fn WrappingStyle(
        &self,
        parent: usize,
        annotate: bool,
    ) -> Result<Option<Self::Style>, SerializationError>;
    fn InlineStyle(
        &self,
        node: usize,
        wrapping: Option<&Self::Style>,
        annotate: bool,
        sanitize: bool,
        force_inline: bool,
        remove_float: bool,
    ) -> Result<Self::Style, SerializationError>;
    fn TextWrappingStyle(
        &self,
        wrapping: &Self::Style,
        sanitize: bool,
    ) -> Result<Self::Style, SerializationError>;
    fn FullySelectedRootStyle(&self, node: usize) -> Result<Self::Style, SerializationError>;
    fn StyleText<'a>(&self, style: &'a Self::Style) -> &'a [u16];
}

fn Tag(document: &MarkupDocument<'_>, node: usize, name: &str) -> bool {
    document.Kind(node) == MarkupNodeKind::Element
        && document
            .QualifiedName(node)
            .into_iter()
            .eq(name.encode_utf16())
}
/// StyledMarkupTraverser<Strategy>: EditingStrategy walks NodeTraversal and
/// EditingInFlatTreeStrategy walks FlatTreeTraversal of the same Document.
impl MarkupDocument<'_> {
    pub fn Parent(&self, node: usize, tree: MarkupTree) -> Option<usize> {
        match tree {
            MarkupTree::DOM => self.0.Node(node).Parent(),
            MarkupTree::Flat => self.0.FlatTreeParent(node),
        }
    }
    fn ChildAtInTree(&self, node: usize, index: usize, tree: MarkupTree) -> Option<usize> {
        match tree {
            MarkupTree::DOM => self.0.Node(node).Children().get(index).copied(),
            MarkupTree::Flat => self.0.FlatTreeChildren(node).get(index).copied(),
        }
    }
    pub fn FirstChild(&self, node: usize, tree: MarkupTree) -> Option<usize> {
        self.ChildAtInTree(node, 0, tree)
    }
    pub fn NextSibling(&self, node: usize, tree: MarkupTree) -> Option<usize> {
        let parent = self.Parent(node, tree)?;
        let index = match tree {
            MarkupTree::DOM => self.0.Node(parent).Children().iter().position(|c| *c == node),
            MarkupTree::Flat => self.0.FlatTreeChildren(parent).iter().position(|c| *c == node),
        }?;
        self.ChildAtInTree(parent, index + 1, tree)
    }
}
fn TablePart(d: &MarkupDocument<'_>, n: usize) -> bool {
    [
        "tbody", "tfoot", "thead", "tr", "td", "th", "caption", "colgroup",
    ]
    .iter()
    .any(|name| Tag(d, n, name))
}
fn Presentational(d: &MarkupDocument<'_>, n: usize) -> bool {
    [
        "b", "strong", "i", "em", "u", "s", "strike", "sub", "sup", "font", "tt", "big", "small",
    ]
    .iter()
    .any(|name| Tag(d, n, name))
}
fn Descendant(
    d: &MarkupDocument<'_>,
    mut n: usize,
    ancestor: usize,
    tree: MarkupTree,
) -> bool {
    while let Some(parent) = d.Parent(n, tree) {
        if parent == ancestor {
            return true;
        }
        n = parent;
    }
    false
}
fn NextSkippingChildren(
    d: &MarkupDocument<'_>,
    mut n: usize,
    tree: MarkupTree,
) -> Option<usize> {
    loop {
        if let Some(next) = d.NextSibling(n, tree) {
            return Some(next);
        }
        n = d.Parent(n, tree)?;
    }
}
fn Next(d: &MarkupDocument<'_>, n: usize, tree: MarkupTree) -> Option<usize> {
    d.FirstChild(n, tree)
        .or_else(|| NextSkippingChildren(d, n, tree))
}
fn AncestorTag(
    d: &MarkupDocument<'_>,
    mut n: usize,
    names: &[&str],
    tree: MarkupTree,
) -> Option<usize> {
    while let Some(parent) = d.Parent(n, tree) {
        if names.iter().any(|name| Tag(d, parent, name)) {
            return Some(parent);
        }
        n = parent;
    }
    None
}
struct Traverser<'a, D: StyledMarkupDocument> {
    document: &'a D,
    markup: MarkupDocument<'a>,
    accumulator: StyledMarkupAccumulator<'a>,
    last_closed: Option<usize>,
    wrapping_style: Option<D::Style>,
    tree: MarkupTree,
    emitting: bool,
}
impl<'a, D: StyledMarkupDocument> Traverser<'a, D> {
    fn ApplyWrappingStyle(&self, node: usize) -> bool {
        self.last_closed.is_some_and(|last| {
            self.markup.Parent(last, self.tree) == self.markup.Parent(node, self.tree)
        }) && self.wrapping_style.is_some()
    }
    fn NeedsInlineStyle(&self, node: usize) -> bool {
        let facts = self.document.Facts(node);
        facts.is_html_element
            && (self.accumulator.options.annotate_for_interchange
                || self.accumulator.options.convert_blocks_to_inlines && facts.enclosing_block)
    }
    fn InlineStyle(
        &self,
        node: usize,
        remove_float: bool,
    ) -> Result<D::Style, SerializationError> {
        let options = self.accumulator.options;
        self.document.InlineStyle(
            node,
            if self.ApplyWrappingStyle(node) {
                self.wrapping_style.as_ref()
            } else {
                None
            },
            options.annotate_for_interchange,
            options.for_markup_sanitization,
            options.convert_blocks_to_inlines && self.document.Facts(node).enclosing_block,
            remove_float,
        )
    }
    fn WrapWithNode(&mut self, node: usize) -> Result<(), SerializationError> {
        if !self.emitting {
            return Ok(());
        }
        if self.markup.Kind(node) != MarkupNodeKind::Element {
            return Ok(());
        }
        let style = if style::editing_style::ENABLED
            && (self.ApplyWrappingStyle(node) || self.NeedsInlineStyle(node))
        {
            Some(self.InlineStyle(node, true)?)
        } else {
            None
        };
        let open = self.accumulator.ElementMarkup(
            node,
            style.as_ref().map(|s| Some(self.document.StyleText(s))),
        );
        self.accumulator.PushMarkup(open);
        self.accumulator.AppendEndTag(node);
        Ok(())
    }
    fn AppendStartMarkup(&mut self, node: usize) -> Result<(), SerializationError> {
        if !self.emitting {
            return Ok(());
        }
        match self.markup.Kind(node) {
            MarkupNodeKind::Text => {
                // CDATASection is a native Text subclass with a distinct
                // node type in source StyledMarkupTraverser.cc:588–632.
                if self.markup.IsCDATASection(node) {
                    self.accumulator.AppendStartMarkup(node);
                    return Ok(());
                }
                if self
                    .markup
                    .Parent(node, MarkupTree::DOM)
                    .is_some_and(|p| Tag(&self.markup, p, "textarea"))
                {
                    self.accumulator.AppendText(node);
                    return Ok(());
                }
                let style = if self.ApplyWrappingStyle(node) {
                    Some(self.document.TextWrappingStyle(
                        self.wrapping_style.as_ref().unwrap(),
                        self.accumulator.options.for_markup_sanitization,
                    )?)
                } else {
                    None
                };
                let (start, end) = self.accumulator.TextBounds(node);
                let text = if !self.accumulator.options.annotate_for_interchange
                    || AncestorTag(&self.markup, node, &["select"], MarkupTree::DOM).is_some()
                {
                    self.markup.Data(node)[start..end].to_vec()
                } else {
                    self.document.RenderedText(
                        node,
                        start,
                        end,
                        self.accumulator.options.ignore_css_text_transforms,
                    )?
                };
                self.accumulator.AppendTextWithInlineStyle(
                    node,
                    &text,
                    style.as_ref().map(|s| self.document.StyleText(s)),
                    self.document.Facts(node).preserve_breaks,
                );
            }
            MarkupNodeKind::Element => {
                if style::editing_style::ENABLED
                    && (self.document.Facts(node).is_html_element
                        && self.accumulator.options.annotate_for_interchange
                        || self.ApplyWrappingStyle(node))
                {
                    let style = self.InlineStyle(node, false)?;
                    self.accumulator
                        .AppendElementWithInlineStyle(node, Some(self.document.StyleText(&style)));
                } else {
                    self.accumulator.AppendElement(node);
                }
            }
            _ => self.accumulator.AppendStartMarkup(node),
        }
        Ok(())
    }
    fn AppendEndMarkup(&mut self, node: usize) {
        if self.emitting && self.markup.Kind(node) == MarkupNodeKind::Element {
            self.accumulator.AppendEndTag(node);
        }
    }
    fn ContainsOnlyBR(&self, node: usize) -> bool {
        self.markup.ChildCount(node) == 1
            && Tag(&self.markup, self.markup.ChildAt(node, 0), "br")
    }
    fn HasSelectableDescendants(&self, node: usize, cache: &mut HashMap<usize, bool>) -> bool {
        let facts = self.document.Facts(node);
        if !facts.has_layout_object || facts.selectable {
            return true;
        }
        if let Some(result) = cache.get(&node) {
            return *result;
        }
        let mut child = self.markup.FirstChild(node, self.tree);
        while let Some(n) = child {
            if self.HasSelectableDescendants(n, cache) {
                cache.insert(node, true);
                return true;
            }
            child = self.markup.NextSibling(n, self.tree);
        }
        cache.insert(node, false);
        false
    }
    fn Traverse(
        &mut self,
        start: Option<usize>,
        past_end: Option<usize>,
    ) -> Result<Option<usize>, SerializationError> {
        let mut ancestors_to_close = Vec::new();
        let mut has_selectable_descendants = HashMap::new();
        let mut current = start;
        let mut last_closed = None;
        while let Some(node) = current.filter(|n| Some(*n) != past_end) {
            let mut next;
            if self.tree == MarkupTree::Flat && self.document.Facts(node).user_agent_shadow_host {
                let old_tree = self.tree;
                let old_wrapping = self.wrapping_style.clone();
                self.tree = MarkupTree::DOM;
                self.wrapping_style = if self.emitting {
                    match self
                        .last_closed
                        .and_then(|n| self.markup.Parent(n, MarkupTree::DOM))
                        .filter(|n| self.markup.Kind(*n) == MarkupNodeKind::Element)
                    {
                        Some(parent) => self.document.WrappingStyle(
                            parent,
                            self.accumulator.options.annotate_for_interchange,
                        )?,
                        None => None,
                    }
                } else {
                    None
                };
                last_closed = self.Traverse(
                    Some(node),
                    NextSkippingChildren(&self.markup, node, MarkupTree::DOM),
                )?;
                self.tree = old_tree;
                self.wrapping_style = old_wrapping;
                next = NextSkippingChildren(&self.markup, node, self.tree);
            } else {
                next = Next(&self.markup, node, self.tree);
                let facts = self.document.Facts(node);
                if facts.enclosing_block
                    && facts.can_have_children_for_editing
                    && next == past_end
                    && !self.ContainsOnlyBR(node)
                    && !TablePart(&self.markup, node)
                {
                    current = next;
                    continue;
                }
                let skip = self.accumulator.options.skip_unselectable_content
                    && facts.has_layout_object
                    && !facts.selectable
                    && !self.HasSelectableDescendants(node, &mut has_selectable_descendants);
                let unrendered = facts.display_contents
                    || AncestorTag(&self.markup, node, &["select"], MarkupTree::DOM).is_some()
                    || self.accumulator.options.for_markup_sanitization
                        && Tag(&self.markup, node, "iframe");
                if (facts.has_layout_object || unrendered) && !skip {
                    self.AppendStartMarkup(node)?;
                    if self.markup.FirstChild(node, self.tree).is_some() {
                        if next == past_end && self.ContainsOnlyBR(node) {
                            let br = next.ok_or(SerializationError::InvalidRange)?;
                            self.AppendStartMarkup(br)?;
                            self.AppendEndMarkup(br);
                            last_closed = Some(br);
                        } else {
                            ancestors_to_close.push(node);
                            current = next;
                            continue;
                        }
                    } else {
                        self.AppendEndMarkup(node);
                        last_closed = Some(node);
                    }
                } else {
                    next = NextSkippingChildren(&self.markup, node, self.tree);
                    if past_end.is_some_and(|end| Descendant(&self.markup, end, node, self.tree)) {
                        next = past_end;
                    }
                }
            }
            if self.markup.NextSibling(node, self.tree).is_some() && next != past_end {
                current = next;
                continue;
            }
            while let Some(&ancestor) = ancestors_to_close.last() {
                if next.is_some_and(|n| {
                    Some(n) != past_end && Descendant(&self.markup, n, ancestor, self.tree)
                }) {
                    break;
                }
                self.AppendEndMarkup(ancestor);
                last_closed = Some(ancestor);
                ancestors_to_close.pop();
            }
            let next_parent = next.and_then(|n| self.markup.Parent(n, self.tree));
            if next != past_end && Some(node) != next_parent {
                let last = last_closed
                    .filter(|last| Descendant(&self.markup, node, *last, self.tree))
                    .unwrap_or(node);
                let mut parent = self.markup.Parent(last, self.tree);
                while let Some(n) = parent.filter(|n| Some(*n) != next_parent) {
                    if self.document.Facts(n).has_layout_object {
                        self.WrapWithNode(n)?;
                        last_closed = Some(n);
                    }
                    parent = self.markup.Parent(n, self.tree);
                }
            }
            current = next;
        }
        while let Some(ancestor) = ancestors_to_close.pop() {
            self.AppendEndMarkup(ancestor);
            last_closed = Some(ancestor);
        }
        Ok(last_closed)
    }
}

pub fn CreateMarkup<D: StyledMarkupDocument>(
    document: &D,
    range: MarkupRange<usize>,
    tree: MarkupTree,
    options: CreateMarkupOptions,
) -> Result<Vec<u16>, SerializationError> {
    let markup = MarkupDocument(document.GetDocument());
    let mut first = range.first_node;
    let mut accumulator = StyledMarkupAccumulator::new(markup, range.start, range.end, options);
    if options.annotate_for_interchange && range.interchange_newline_at_start {
        accumulator.AppendInterchangeNewline();
        if range.only_interchange_newline {
            return Ok(accumulator.TakeResults());
        }
        first = range.first_node_after_start_newline;
        if first == range.past_end {
            return Ok(accumulator.TakeResults());
        }
    }
    let mut last_closed = range.highest_node_to_serialize;
    let mut append_parent = false;
    if last_closed.is_none() {
        // Dry traversal has the identical renderability/selection policy but no
        // text/style/raster work or markup allocation.
        let mut dry = Traverser {
            document,
            markup,
            accumulator: StyledMarkupAccumulator::new(
                markup,
                None,
                None,
                CreateMarkupOptions::default(),
            ),
            last_closed: None,
            wrapping_style: None,
            tree,
            emitting: false,
        };
        last_closed = dry.Traverse(first, range.past_end)?;
        if let Some(last) = last_closed {
            if markup.Kind(last) == MarkupNodeKind::Text {
                if let Some(parent) = markup
                    .Parent(last, tree)
                    .filter(|p| Presentational(&markup, *p))
                {
                    last_closed = Some(parent);
                    append_parent = true;
                }
            } else if TablePart(&markup, last) {
                if let Some(table) = AncestorTag(&markup, last, &["table"], tree) {
                    last_closed = Some(table);
                    append_parent = true;
                }
            } else if ["li", "dt", "dd"]
                .iter()
                .any(|tag| Tag(&markup, last, tag))
            {
                if let Some(list) =
                    AncestorTag(&markup, last, &["ul", "ol", "dl"], MarkupTree::DOM)
                {
                    last_closed = Some(list);
                    append_parent = true;
                }
            }
        }
    }
    let wrapping_style = match last_closed
        .and_then(|n| markup.Parent(n, tree))
        .filter(|n| markup.Kind(*n) == MarkupNodeKind::Element)
    {
        Some(parent) => document.WrappingStyle(parent, options.annotate_for_interchange)?,
        None => None,
    };
    let mut traverser = Traverser {
        document,
        markup,
        accumulator,
        last_closed,
        wrapping_style,
        tree,
        emitting: true,
    };
    let closed = traverser.Traverse(first, range.past_end)?;
    if let (Some(highest), Some(last)) = (range.highest_node_to_serialize, closed) {
        let mut ancestor = markup.Parent(last, tree);
        while let Some(node) = ancestor {
            if !Tag(&markup, node, "mtr") {
                if Some(node) == range.fully_selected_root && !options.convert_blocks_to_inlines {
                    if style::editing_style::ENABLED {
                        let style = document.FullySelectedRootStyle(node)?;
                        traverser
                            .accumulator
                            .WrapWithStyleNode(document.StyleText(&style));
                    }
                } else {
                    traverser.WrapWithNode(node)?;
                }
            }
            if node == highest {
                break;
            }
            ancestor = markup.Parent(node, tree);
        }
    } else if append_parent {
        if let Some(node) = last_closed {
            traverser.WrapWithNode(node)?;
        }
    }
    if !closed.is_some_and(|n| Tag(&markup, n, "br"))
        && options.annotate_for_interchange
        && range.interchange_newline_at_end
    {
        traverser.accumulator.AppendInterchangeNewline();
    }
    Ok(traverser.accumulator.TakeResults())
}

#[cfg(test)]
mod tests;
