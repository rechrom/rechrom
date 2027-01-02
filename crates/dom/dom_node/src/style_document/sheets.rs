use super::*;
use cssom::{CSSStyleSheet, StyleSheetAllocators};

impl IStyleSheetSource for Document {
    fn VisitVTTStyleSheets(
        &self,
        track: usize,
        visitor: &mut dyn FnMut(&std::rc::Rc<CSSStyleSheet>),
    ) {
        Document::VisitVTTStyleSheets(self, track, visitor)
    }
    fn CSSParserEnvironment(&self) -> CSSParserEnvironment<'_> {
        Document::CSSParserEnvironment(self)
    }
    fn ActiveStyleSheetsWithTreeScopes(&self) -> Vec<(usize, &CSSStyleSheet)> {
        Document::ActiveStyleSheetsWithTreeScopes(self)
    }
    fn RegisteredSheets(&self) -> &[CSSStyleSheet] {
        self.StyleSheets(None)
    }
    fn StyleSheetAllocators(&self) -> &StyleSheetAllocators {
        Document::StyleSheetAllocators(self)
    }
    fn HasPendingCSSOMEdits(&self) -> bool {
        Document::HasPendingCSSOMEdits(self)
    }
    fn IsStyleSheetAdoptedByTreeScope(&self, identity: u64, scope: usize) -> bool {
        Document::IsStyleSheetAdoptedByTreeScope(self, identity, scope)
    }
}
