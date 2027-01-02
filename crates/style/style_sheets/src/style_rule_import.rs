/*
 * (C) 1999-2003 Lars Knoll (knoll@kde.org)
 * (C) 2002-2003 Dirk Mueller (mueller@kde.org)
 * Copyright (C) 2002, 2005, 2006, 2008, 2009, 2010, 2012 Apple Inc.
 * GNU Library General Public License, version 2 or later. See COPYING.LIB.
 */
// cpp: third_party/blink/renderer/core/css/style_rule_import.h:44-86,122-141
// cpp: third_party/blink/renderer/core/css/style_rule_import.cc:44-67,154,244-246
// The parser builds this rule and the owning StyleSheetContents retains it.
// The resource fetch (.cc:154-242) and ResourceClient completion belong to the
// document loader: RequestStyleSheet records the request and the loader
// attaches the parsed child contents. This source pair stores MediaQuerySet;
// it contains no media evaluation or result flags.

#![allow(non_snake_case, non_camel_case_types)]

use crate::css_origin_clean::OriginClean;
use crate::parsed_style_sheet::QuerySet;
use crate::style_rule::{LayerName, LayerNameAsString, RuleType};
use crate::style_scope::StyleScope;
use crate::style_sheet_contents::StyleSheetContents;
use foundation::String;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use style_parser::execution_context::CSSReferrerPolicy;

// platform/loader/fetch/cross_origin_attribute_value.h:16-20.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrossOriginAttributeValue {
    kCrossOriginAttributeNotSet,
    kCrossOriginAttributeAnonymous,
    kCrossOriginAttributeUseCredentials,
}

// css_url_data.h:55-58. Preserve null versus empty integrity strings.
#[derive(Clone)]
pub struct CSSUrlRequestModifiers {
    pub cross_origin: CrossOriginAttributeValue,
    pub integrity: String,
    pub referrer_policy: Option<CSSReferrerPolicy>,
}
impl Default for CSSUrlRequestModifiers {
    fn default() -> Self {
        Self {
            cross_origin: CrossOriginAttributeValue::kCrossOriginAttributeNotSet,
            integrity: String::default(),
            referrer_policy: None,
        }
    }
}

// cpp: style_rule_import.h:122-141
pub struct StyleRuleImport {
    parent_style_sheet: RefCell<Option<Weak<StyleSheetContents>>>,
    str_href: String,
    layer: LayerName,
    scope: Option<Rc<StyleScope>>,
    supports_string: String,
    media_queries: Rc<QuerySet>,
    style_sheet: RefCell<Option<Rc<StyleSheetContents>>>,
    /// The attached child sheet's @font-face rules as the loader projected
    /// them (their compiled descriptor owners keep their identity). Rechrom
    /// registers web fonts from these CSSOM projections, not from RuleSet.
    imported_font_faces: RefCell<cssom::css_style_sheet::FontFaceRules<cssom::CSSFontFaceRule>>,
    requested: Cell<bool>,
    supported: bool,
    origin_clean: OriginClean,
    modifiers: CSSUrlRequestModifiers,
}
impl StyleRuleImport {
    // cpp: style_rule_import.cc:44-67
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        href: String,
        layer: LayerName,
        scope: Option<Rc<StyleScope>>,
        supported: bool,
        supports_string: String,
        media_queries: Rc<QuerySet>,
        origin_clean: OriginClean,
        modifiers: &CSSUrlRequestModifiers,
    ) -> Self {
        Self {
            parent_style_sheet: RefCell::new(None),
            str_href: href,
            layer,
            scope,
            supports_string,
            media_queries,
            style_sheet: RefCell::new(None),
            imported_font_faces: Default::default(),
            requested: Cell::new(false),
            supported,
            origin_clean,
            modifiers: modifiers.clone(),
        }
    }
    // cpp: style_rule_import.h:54-86,146-148
    pub fn GetType(&self) -> RuleType {
        RuleType::kImport
    }
    pub fn ParentStyleSheet(&self) -> Option<Rc<StyleSheetContents>> {
        self.parent_style_sheet
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
    }
    pub fn SetParentStyleSheet(&self, sheet: &Rc<StyleSheetContents>) {
        *self.parent_style_sheet.borrow_mut() = Some(Rc::downgrade(sheet));
    }
    pub fn ClearParentStyleSheet(&self) {
        self.parent_style_sheet.borrow_mut().take();
    }
    pub fn Href(&self) -> String {
        self.str_href.clone()
    }
    pub fn GetStyleSheet(&self) -> Option<Rc<StyleSheetContents>> {
        self.style_sheet.borrow().clone()
    }
    /// The loader's completion of the fetch this rule requested
    /// (cpp: style_rule_import.cc:84-148 publishes the child contents).
    pub fn AttachImportedContents(&self, contents: Rc<StyleSheetContents>) {
        *self.style_sheet.borrow_mut() = Some(contents);
    }
    /// A CSSOM snapshot keeps the same loaded child and its projected
    /// descriptors. The rule's parent is the new StyleSheetContents.
    pub(crate) fn RetainLoadedSheet(&self, source: &Self) {
        if let Some(child) = source.GetStyleSheet() {
            self.AttachImportedContents(child);
            self.SetImportedFontFaces(source.imported_font_faces.borrow().clone());
        }
    }
    pub fn SetImportedFontFaces(&self, font_faces: cssom::css_style_sheet::FontFaceRules<cssom::CSSFontFaceRule>) {
        *self.imported_font_faces.borrow_mut() = font_faces;
    }
    pub fn ImportedFontFaces(&self) -> Vec<cssom::CSSFontFaceRule> {
        self.imported_font_faces.borrow().to_vec()
    }
    pub fn MediaQueries(&self) -> Rc<QuerySet> {
        self.media_queries.clone()
    }
    pub fn IsLayered(&self) -> bool {
        !self.layer.is_empty()
    }
    pub fn GetLayerName(&self) -> &LayerName {
        &self.layer
    }
    pub fn GetScope(&self) -> Option<Rc<StyleScope>> {
        self.scope.clone()
    }
    pub fn IsSupported(&self) -> bool {
        self.supported
    }
    pub fn IsOriginClean(&self) -> bool {
        self.origin_clean == OriginClean::kTrue
    }
    pub fn GetModifiers(&self) -> &CSSUrlRequestModifiers {
        &self.modifiers
    }
    pub fn GetSupportsString(&self) -> String {
        self.supports_string.clone()
    }
    // cpp: style_rule_import.cc:154. The fetch itself is the loader's.
    pub fn RequestStyleSheet(&self) {
        self.requested.set(true);
    }
    pub fn IsStyleSheetRequested(&self) -> bool {
        self.requested.get()
    }
    // cpp: style_rule_import.cc:244-246
    pub fn GetLayerNameAsString(&self) -> String {
        LayerNameAsString(&self.layer)
    }
}
