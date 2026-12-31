// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::UpdateActiveStyleSheets (style_engine.cc:673-734).
//! The document synchronizes owners and retains both lists until commit.
//! The selected service chooses author sheets in cascade order.
#![allow(non_snake_case)]

use cssom::css_style_sheet::CSSStyleSheet;
use dom::Document;
use std::{collections::HashMap, rc::Rc, sync::Arc};
use style_model::cascade_origin::CascadeOrigin;

/// Failure before new sheets and their scopes can be committed. The
/// document maps this to its lifecycle error at the Style boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleSheetError {
    WrongDocument,
    Unsupported(&'static str),
}

/// UA input preserves immutable stylesheet ownership across the host boundary.
/// Borrowed CSSOM values still compare by value; shared sheets are retained
/// directly, like CSSDefaultStyleSheets' owners in Blink. An edit through
/// Rc::make_mut creates a different owner while the engine retains the old one.
#[derive(Clone, Copy)]
pub enum UserAgentStyleSheetInput<'a> {
    Borrowed(&'a [CSSStyleSheet]),
    Shared(&'a [Rc<CSSStyleSheet>]),
}

impl<'a> From<&'a [CSSStyleSheet]> for UserAgentStyleSheetInput<'a> {
    fn from(sheets: &'a [CSSStyleSheet]) -> Self {
        Self::Borrowed(sheets)
    }
}

impl<'a, const N: usize> From<&'a [CSSStyleSheet; N]> for UserAgentStyleSheetInput<'a> {
    fn from(sheets: &'a [CSSStyleSheet; N]) -> Self {
        Self::Borrowed(sheets)
    }
}

impl<'a> From<&'a Vec<CSSStyleSheet>> for UserAgentStyleSheetInput<'a> {
    fn from(sheets: &'a Vec<CSSStyleSheet>) -> Self {
        Self::Borrowed(sheets)
    }
}

impl<'a> From<&'a [Rc<CSSStyleSheet>]> for UserAgentStyleSheetInput<'a> {
    fn from(sheets: &'a [Rc<CSSStyleSheet>]) -> Self {
        Self::Shared(sheets)
    }
}

impl<'a> From<&'a Vec<Rc<CSSStyleSheet>>> for UserAgentStyleSheetInput<'a> {
    fn from(sheets: &'a Vec<Rc<CSSStyleSheet>>) -> Self {
        Self::Shared(sheets)
    }
}

impl<'a> UserAgentStyleSheetInput<'a> {
    fn len(self) -> usize {
        match self {
            Self::Borrowed(sheets) => sheets.len(),
            Self::Shared(sheets) => sheets.len(),
        }
    }
    fn sheet(self, index: usize) -> &'a CSSStyleSheet {
        match self {
            Self::Borrowed(sheets) => &sheets[index],
            Self::Shared(sheets) => &sheets[index],
        }
    }
    fn shared(self, index: usize) -> Option<&'a Rc<CSSStyleSheet>> {
        match self {
            Self::Borrowed(_) => None,
            Self::Shared(sheets) => Some(&sheets[index]),
        }
    }
}

pub type SheetList = Arc<Vec<(Rc<CSSStyleSheet>, CascadeOrigin)>>;
pub type ScopeList = Arc<Vec<Option<usize>>>;

/// A live collection request. The two lists are always produced together.
pub struct StyleSheetRequest<'a> {
    document: &'a Document,
    ua: UserAgentStyleSheetInput<'a>,
    previous: &'a SheetList,
    previous_scopes: &'a ScopeList,
    revision_matches: bool,
    ua_unchanged: bool,
}

pub struct PreparedStyleSheets<'a> {
    document: &'a Document,
    sheets: SheetList,
    scopes: ScopeList,
    ua_unchanged: bool,
}

impl PreparedStyleSheets<'_> {
    /// A collector shared by multiple documents may return only the
    /// requesting document's lists. Validate both before handing them off.
    pub fn IntoParts(
        self,
        document: &Document,
    ) -> Result<(SheetList, ScopeList, bool), StyleSheetError> {
        if !std::ptr::eq(document, self.document) {
            return Err(StyleSheetError::WrongDocument);
        }
        Ok((self.sheets, self.scopes, self.ua_unchanged))
    }
}

/// Collect author sheets on a cache miss. The selection must stay valid
/// until the document's sheet revision or UA sheet list changes. A failed
/// call discards the pending list and leaves the committed list intact.
// Kept: StyleSheetCollection::PrepareUpdateActiveStyleSheets embedder service, default impl in style_active_sheets.
pub trait IActiveStyleSheetsEngine {
    fn CollectActiveStyleSheets(
        &self,
        context: &mut ActiveStyleSheetsContext<'_>,
    ) -> Result<(), StyleSheetError>;

    /// The instance can still be serving other frames.
    fn DidDetach(&self, _document: dom::Node) {}
}

#[derive(Default)]
pub struct ActiveStyleSheetsEngine;

impl IActiveStyleSheetsEngine for ActiveStyleSheetsEngine {
    fn CollectActiveStyleSheets(
        &self,
        context: &mut ActiveStyleSheetsContext<'_>,
    ) -> Result<(), StyleSheetError> {
        // DOM supplies tree-ordered candidates followed by the adopted sheets
        // of each scope. One adopted sheet can legitimately occur many times.
        let candidates = context.Candidates();
        let count = candidates.len();
        context.sheets.reserve(count);
        context.scopes.reserve(count);
        for candidate in candidates {
            context.Append(candidate)?;
        }
        Ok(())
    }
}

/// A live CSSOM owner and its particular occurrence in a tree scope.
/// An adopted sheet's owner_node_id alone cannot identify its scope.
#[derive(Clone, Copy)]
pub struct ActiveStyleSheetCandidate<'a> {
    document: &'a Document,
    scope: usize,
    sheet: &'a CSSStyleSheet,
}

impl<'a> ActiveStyleSheetCandidate<'a> {
    pub fn Scope(&self) -> dom::Node {
        self.document.NodeHandle(self.scope)
    }

    pub fn Sheet(&self) -> &'a CSSStyleSheet {
        self.sheet
    }
}

/// One rebuild after style element synchronization. A collector can only
/// append author entries. Style owns the UA prefix and the committed list.
pub struct ActiveStyleSheetsContext<'a> {
    document: &'a Document,
    previous: HashMap<(u64, u64, u8), &'a Rc<CSSStyleSheet>>,
    sheets: Vec<(Rc<CSSStyleSheet>, CascadeOrigin)>,
    scopes: Vec<Option<usize>>,
    reused: usize,
    copied: usize,
}

impl<'a> ActiveStyleSheetsContext<'a> {
    pub fn GetDocument(&self) -> &'a Document {
        self.document
    }

    /// Eligible author sheets, including shadow and constructed sheets.
    /// Prefer these CSSOM owners over reading or parsing the source again.
    pub fn Candidates(&self) -> impl ExactSizeIterator<Item = ActiveStyleSheetCandidate<'a>> + 'a {
        let document = self.document;
        document
            .ActiveStyleSheetsWithTreeScopes()
            .into_iter()
            .map(move |(scope, sheet)| ActiveStyleSheetCandidate {
                document,
                scope,
                sheet,
            })
    }

    /// Add the selected occurrence without changing its scope or origin.
    pub fn Append(
        &mut self,
        candidate: ActiveStyleSheetCandidate<'a>,
    ) -> Result<(), StyleSheetError> {
        if !std::ptr::eq(self.document, candidate.document) {
            return Err(StyleSheetError::WrongDocument);
        }
        let sheet = self.Retain(candidate.sheet, CascadeOrigin::kAuthor);
        self.sheets.push((sheet, CascadeOrigin::kAuthor));
        self.scopes.push(Some(candidate.scope));
        Ok(())
    }

    // CSSOM owner metadata and in-place edits can change without a new
    // identity. Reuse the previous owner only when its value still matches.
    fn Retain(&mut self, sheet: &CSSStyleSheet, origin: CascadeOrigin) -> Rc<CSSStyleSheet> {
        let key = (sheet.Identity(), sheet.Revision(), origin as u8);
        if let Some(previous) = self.previous.get(&key).filter(|previous| {
            previous.HasCurrentSource() == sheet.HasCurrentSource() && previous.as_ref() == sheet
        }) {
            self.reused += 1;
            (*previous).clone()
        } else {
            self.copied += 1;
            Rc::new(sheet.clone())
        }
    }
}

impl<'a> StyleSheetRequest<'a> {
    pub fn new(
        document: &'a Document,
        ua: UserAgentStyleSheetInput<'a>,
        previous: &'a SheetList,
        previous_scopes: &'a ScopeList,
        previous_revision: Option<u64>,
    ) -> Self {
        let mut trace = browser_tracing::span("style_rules", "StyleEngine.UpdateActiveStyle");
        let mut previous_ua = previous
            .iter()
            .filter(|(_, origin)| *origin == CascadeOrigin::kUserAgent)
            .map(|(sheet, _)| sheet);
        let mut shared_checks = 0;
        let mut value_comparisons = 0;
        let ua_unchanged = (0..ua.len()).all(|index| {
            let Some(previous) = previous_ua.next() else {
                return false;
            };
            if let Some(shared) = ua.shared(index) {
                shared_checks += 1;
                Rc::ptr_eq(previous, shared)
            } else {
                value_comparisons += 1;
                previous.as_ref() == ua.sheet(index)
            }
        }) && previous_ua.next().is_none();
        trace.set("ua_shared_owner_checks", shared_checks as f64);
        trace.set("ua_value_comparisons", value_comparisons as f64);
        Self {
            document,
            ua,
            previous,
            previous_scopes,
            revision_matches: previous_revision == Some(document.StyleState().sheet_revision),
            ua_unchanged,
        }
    }

    /// Reuse is legal only for the same owners, scope order and UA prefix.
    pub fn Cached(&self) -> Option<PreparedStyleSheets<'a>> {
        if self.revision_matches && self.ua_unchanged {
            Some(PreparedStyleSheets {
                document: self.document,
                sheets: self.previous.clone(),
                scopes: self.previous_scopes.clone(),
                ua_unchanged: true,
            })
        } else {
            None
        }
    }

    /// Always start with the UA prefix. Failed author collection never
    /// replaces either committed list.
    pub fn Collect(
        self,
        collection: &dyn IActiveStyleSheetsEngine,
    ) -> Result<PreparedStyleSheets<'a>, StyleSheetError> {
        let document = self.document;
        let ua = self.ua;
        let mut trace = browser_tracing::span("style_rules", "StyleEngine.SnapshotActiveSheets");
        let previous = self
            .previous
            .iter()
            .map(|(sheet, origin)| ((sheet.Identity(), sheet.Revision(), *origin as u8), sheet))
            .collect();
        let mut pending = ActiveStyleSheetsContext {
            document,
            previous,
            sheets: Vec::with_capacity(ua.len()),
            scopes: vec![None; ua.len()],
            reused: 0,
            copied: 0,
        };
        let mut shared_ua = 0;
        for index in 0..ua.len() {
            let sheet = if let Some(shared) = ua.shared(index) {
                shared_ua += 1;
                shared.clone()
            } else {
                pending.Retain(ua.sheet(index), CascadeOrigin::kUserAgent)
            };
            pending.sheets.push((sheet, CascadeOrigin::kUserAgent));
        }
        collection.CollectActiveStyleSheets(&mut pending)?;
        trace.set("reused", pending.reused as f64);
        trace.set("copied", pending.copied as f64);
        trace.set("shared_ua", shared_ua as f64);
        Ok(PreparedStyleSheets {
            document,
            sheets: Arc::new(pending.sheets),
            scopes: Arc::new(pending.scopes),
            ua_unchanged: self.ua_unchanged,
        })
    }
}
