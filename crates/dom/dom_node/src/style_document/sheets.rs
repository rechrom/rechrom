// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Borrow the stylesheet collection for the current document. Reading a
//! pending bit, a parser allocator or a scope never collects active sheets.
//! Blink StyleSheetCollection::PrepareUpdateActiveStyleSheets and
//! ScopedStyleResolver::ImplicitScopeTrigger.
use super::{CSSParserEnvironment, StyleDocumentContext};
use crate::Document;
use cssom::{CSSStyleSheet, StyleSheetAllocators};

#[derive(Clone, Copy)]
enum Source<'a> {
    Native(&'a Document),
    Single {
        root: usize,
        context: &'a StyleDocumentContext,
    },
}

enum ActiveSheets<'a> {
    Scoped(std::vec::IntoIter<(usize, &'a CSSStyleSheet)>),
    Single(usize, std::slice::Iter<'a, CSSStyleSheet>),
}

impl<'a> Iterator for ActiveSheets<'a> {
    type Item = (usize, &'a CSSStyleSheet);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Scoped(iter) => iter.next(),
            Self::Single(root, iter) => iter.next().map(|sheet| (*root, sheet)),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Scoped(iter) => iter.size_hint(),
            Self::Single(_, iter) => iter.size_hint(),
        }
    }
}

impl ExactSizeIterator for ActiveSheets<'_> {}

#[derive(Clone, Copy)]
pub struct StyleSheetCollection<'a>(Source<'a>);

impl<'a> StyleSheetCollection<'a> {
    pub(super) fn from_document(document: &'a Document) -> Self {
        Self(Source::Native(document))
    }

    /// The caller supplies active sheets in cascade order for a single tree.
    pub fn new(root: usize, context: &'a StyleDocumentContext) -> Self {
        Self(Source::Single { root, context })
    }

    /// VTT sheets are owned by the selected text track, in track order.
    pub fn VisitVTTStyleSheets(
        self,
        track: usize,
        visitor: &mut dyn FnMut(&std::rc::Rc<CSSStyleSheet>),
    ) {
        if let Source::Native(document) = self.0 {
            document.VisitVTTStyleSheets(track, visitor);
        }
    }

    pub fn ParserEnvironment(self) -> CSSParserEnvironment<'a> {
        match self.0 {
            Source::Native(document) => document.CSSParserEnvironment(),
            Source::Single { context, .. } => context.parser_environment(),
        }
    }

    /// Called only on an active-sheet cache miss. Keep one entry for each
    /// adoption, including repeated occurrences in the same scope. A single
    /// tree can iterate its existing slice without building a second list.
    pub fn Active(self) -> impl ExactSizeIterator<Item = (usize, &'a CSSStyleSheet)> + 'a {
        match self.0 {
            Source::Native(document) => {
                ActiveSheets::Scoped(document.ActiveStyleSheetsWithTreeScopes().into_iter())
            }
            Source::Single { root, context } => ActiveSheets::Single(root, context.sheets.iter()),
        }
    }

    pub fn Registered(self) -> &'a [CSSStyleSheet] {
        match self.0 {
            Source::Native(document) => document.StyleSheets(None),
            Source::Single { context, .. } => &context.sheets,
        }
    }

    pub fn Allocators(self) -> &'a StyleSheetAllocators {
        match self.0 {
            Source::Native(document) => document.StyleSheetAllocators(),
            Source::Single { context, .. } => &context.sheet_allocator,
        }
    }

    pub fn HasPendingEdits(self) -> bool {
        match self.0 {
            Source::Native(document) => document.HasPendingCSSOMEdits(),
            Source::Single { context, .. } => context.pending,
        }
    }

    pub fn Scopes(self) -> Vec<usize> {
        match self.0 {
            Source::Native(document) => document.ActiveTreeScopes(),
            Source::Single { root, .. } => vec![root],
        }
    }

    pub fn IsAdopted(self, identity: u64, scope: usize) -> bool {
        matches!(self.0, Source::Native(document) if document.IsStyleSheetAdoptedByTreeScope(identity, scope))
    }

    /// Media controls and fullscreen UA rules are conditional on live content.
    pub fn HasMediaElements(self) -> bool {
        matches!(self.0, Source::Native(document) if document.HasMediaElementsForStyle())
    }

    pub fn HasFullscreenElements(self) -> bool {
        matches!(self.0, Source::Native(document) if document.HasFullscreenElements())
    }

    /// Resolve against the owning document. A single tree always uses its root.
    pub fn ScopeRoot(self, scope: Option<&style_values::TreeScope>) -> Option<usize> {
        match self.0 {
            Source::Native(document) => document.StyleTreeScopeRoot(scope),
            Source::Single { root, .. } => Some(root),
        }
    }
}
