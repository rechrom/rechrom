//! ElementInnerTextCollector (Chromium third_party/blink/renderer/core/
//! editing/element_inner_text.cc at 6c1d401f): HTMLElement.innerText's
//! getter over the DOM and the resident layout tree.
//!
//! The DOM is walked here; the layout facts the collector reads from a
//! node's LayoutObject (IsBeingRendered, visibility, IsDisplayBlockLevel,
//! the table cell / row checks and a Text's rendered runs, Layout's
//! `LayoutNode::InnerTextLayoutFacts` / `ForEachInnerTextRun`,
//! element_inner_text.cc:161-211, 219-289) come from [`InnerTextLayout`],
//! which the Page implements over the layout output after
//! UpdateStyleAndLayoutForNode (Element::innerText, element_inner_text.cc:
//! 502-509). The display-lock check is not translated (no display locks
//! are retained), and the TextVisitor is not supported.

use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::Document;

/// The LayoutObject facts of one rendered node.
#[derive(Clone, Copy, Debug, Default)]
pub struct InnerTextFacts {
    /// ComputedStyle::Visibility() == kVisible.
    pub visible: bool,
    /// IsDisplayBlockLevel: not inline and not a table section.
    pub block_level: bool,
    /// display: table-cell / table-row.
    pub table_cell: bool,
    pub table_row: bool,
    /// LayoutTableCell with a next sibling (a tab follows it).
    pub cell_has_next: bool,
    /// ShouldEmitNewlineForTableRow of a LayoutTableRow.
    pub row_needs_newline: bool,
}

/// The layout tree as the collector reads it.
pub trait InnerTextLayout {
    /// The facts of node `id`'s LayoutObject; `None` when it is not being
    /// rendered (no LayoutObject).
    fn Facts(&self, id: u64) -> Option<InnerTextFacts>;
    /// ProcessTextNode / ProcessLayoutText: the rendered (collapsed,
    /// transformed) text runs of Text node `id`, in order.
    fn TextRuns(&self, id: u64, emit: &mut dyn FnMut(&[u16]));
}

/// An [`InnerTextLayout`] over two closures (the embedder's layout-output
/// borrows).
pub struct InnerTextLayoutFns<'a> {
    pub facts: &'a dyn Fn(u64) -> Option<InnerTextFacts>,
    pub runs: &'a dyn Fn(u64, &mut dyn FnMut(&[u16])),
}

impl InnerTextLayout for InnerTextLayoutFns<'_> {
    fn Facts(&self, id: u64) -> Option<InnerTextFacts> {
        (self.facts)(id)
    }
    fn TextRuns(&self, id: u64, emit: &mut dyn FnMut(&[u16])) {
        (self.runs)(id, emit)
    }
}

/// ElementInnerTextCollector::Result (element_inner_text.cc:454-500).
#[derive(Default)]
struct Result {
    builder: Vec<u16>,
    required_line_break_count: usize,
}

impl Result {
    fn EmitNewline(&mut self) {
        self.FlushRequiredLineBreak();
        self.builder.push(u16::from(b'\n'));
    }
    fn EmitRequiredLineBreak(&mut self, count: usize) {
        if count == 0 || self.builder.is_empty() {
            return;
        }
        self.required_line_break_count = self.required_line_break_count.max(count);
    }
    fn EmitTab(&mut self) {
        self.FlushRequiredLineBreak();
        self.builder.push(u16::from(b'\t'));
    }
    fn EmitText(&mut self, text: &[u16]) {
        if text.is_empty() {
            return;
        }
        self.FlushRequiredLineBreak();
        self.builder.extend_from_slice(text);
    }
    fn FlushRequiredLineBreak(&mut self) {
        for _ in 0..self.required_line_break_count {
            self.builder.push(u16::from(b'\n'));
        }
        self.required_line_break_count = 0;
    }
}

struct Collector<'a> {
    document: &'a Document,
    layout: &'a dyn InnerTextLayout,
    result: Result,
}

impl Collector<'_> {
    fn Id(&self, node: usize) -> u64 {
        self.document.Node(node).Id()
    }
    fn IsHTML(&self, node: usize, name: &str) -> bool {
        let value = self.document.Node(node);
        value.Type() == DOMNodeType::kElement
            && value.Namespace() == DOMNamespace::kHTML
            && value.Name() == name
    }
    // element_inner_text.cc:204-211.
    fn ProcessChildren(&mut self, container: usize) {
        let children = self.document.Node(container).Children().to_vec();
        for child in children {
            self.ProcessNode(child);
        }
    }
    // element_inner_text.cc:213-221.
    fn ProcessChildrenWithRequiredLineBreaks(&mut self, node: usize, count: usize) {
        self.result.EmitRequiredLineBreak(count);
        self.ProcessChildren(node);
        self.result.EmitRequiredLineBreak(count);
    }
    // element_inner_text.cc:278-374 ProcessNode.
    fn ProcessNode(&mut self, node: usize) {
        let Some(facts) = self.layout.Facts(self.Id(node)) else {
            return self.ProcessChildren(node);
        };
        if !facts.visible {
            return self.ProcessChildren(node);
        }
        if self.IsHTML(node, "select") {
            return self.ProcessSelectElement(node);
        }
        if self.IsHTML(node, "option") {
            return self.ProcessOptionElement(node);
        }
        if self.document.Node(node).Type() == DOMNodeType::kText {
            return self.ProcessTextNode(node);
        }
        if self.IsHTML(node, "br") {
            self.ProcessChildren(node);
            self.result.EmitNewline();
            return;
        }
        if facts.table_cell {
            self.ProcessChildren(node);
            if facts.cell_has_next {
                self.result.EmitTab();
            }
            return;
        }
        if facts.table_row {
            self.ProcessChildren(node);
            if facts.row_needs_newline {
                self.result.EmitNewline();
            }
            return;
        }
        if self.IsHTML(node, "p") {
            return self.ProcessChildrenWithRequiredLineBreaks(node, 2);
        }
        if facts.block_level {
            return self.ProcessChildrenWithRequiredLineBreaks(node, 1);
        }
        self.ProcessChildren(node);
    }
    // element_inner_text.cc:376-381: HTMLOptionElement::text.
    fn ProcessOptionElement(&mut self, option: usize) {
        self.result.EmitRequiredLineBreak(1);
        let text = self.document.OptionInnerTextUTF16(option);
        self.result.EmitText(&text);
        self.result.EmitRequiredLineBreak(1);
    }
    // element_inner_text.cc:383-408.
    fn ProcessOptGroupElement(&mut self, optgroup: usize) {
        self.result.EmitRequiredLineBreak(1);
        self.ProcessOptionDescendants(optgroup, false);
        self.result.EmitRequiredLineBreak(1);
    }
    // element_inner_text.cc:410-432.
    fn ProcessSelectElement(&mut self, select: usize) {
        self.ProcessOptionDescendants(select, true);
    }
    /// The element descendants of `root` in tree order, an option (and,
    /// under a select, an optgroup) processed and its subtree skipped.
    fn ProcessOptionDescendants(&mut self, root: usize, optgroups: bool) {
        let mut stack: Vec<usize> = self.document.Node(root).Children().iter().rev().copied().collect();
        while let Some(node) = stack.pop() {
            if self.document.Node(node).Type() != DOMNodeType::kElement {
                continue;
            }
            if self.IsHTML(node, "option") {
                self.ProcessOptionElement(node);
            } else if self.IsHTML(node, "optgroup") {
                if optgroups {
                    self.ProcessOptGroupElement(node);
                }
            } else {
                stack.extend(self.document.Node(node).Children().iter().rev().copied());
            }
        }
    }
    // element_inner_text.cc:434-452.
    fn ProcessTextNode(&mut self, node: usize) {
        let id = self.Id(node);
        let result = &mut self.result;
        self.layout.TextRuns(id, &mut |text| result.EmitText(text));
    }
}

/// Element::GetInnerTextWithoutUpdate -> ElementInnerTextCollector::RunOn
/// (element_inner_text.cc:99-141, 511-513) for element `element`: an
/// element that is not being rendered (and is not display: contents, which
/// has no LayoutObject either and is read through its children) answers
/// its textContent.
pub fn ElementInnerText(
    document: &Document,
    element: usize,
    display_contents: bool,
    layout: &dyn InnerTextLayout,
) -> Vec<u16> {
    let mut collector = Collector {
        document,
        layout,
        result: Result::default(),
    };
    if layout.Facts(document.Node(element).Id()).is_none() && !display_contents {
        return document.TextContentUTF16(element).to_vec();
    }
    if collector.IsHTML(element, "select") {
        collector.ProcessSelectElement(element);
    } else if collector.IsHTML(element, "option") {
        collector.ProcessOptionElement(element);
    } else {
        collector.ProcessChildren(element);
    }
    collector.result.builder
}
