//! CSSStyleSheet, CSSRuleList and DocumentOrShadowRoot style-sheet members
//! (Blink core/css/css_style_sheet.cc, style_sheet_list.cc,
//! core/dom/tree_scope.cc adoptedStyleSheets), moved from the
//! `stylesheet*` / `adoptedStyleSheet*` / `constructedStylesheet*` arms of
//! `DOMJavaScriptBindings::call` in crates/script/webapi/webapi/src/dom_bindings.rs.
//! The sheets themselves are the Document's `cssom` owners; Style lifecycle
//! work leaves through `doors::InvalidateStyle` / `doors::EmitStyleSheet`.

use std::cell::RefCell;

use dom::persistent_document::DOMNodeType;
use dom::DOM;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind,
};
use webapi_bindings::host_result::{type_error, value as host_value};

use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::bindings::{CSSBindingServices, CSSDoors};
use crate::doors::{EmitStyleSheet, InvalidateStyle};
use crate::idl::{
    CSSRuleImpl, CSSRuleListImpl, CSSStyleRuleImpl, CSSStyleSheetImpl, CSSStyleSheetInit,
    StyleSheetImpl, StyleSheetListImpl,
};

/// The host members `Call` implements.
pub fn IsStyleSheetMember(member: &str) -> bool {
    matches!(
        member,
        "stylesheetConstruct"
            | "stylesheetReplaceSync"
            | "adoptedStyleSheetCount"
            | "adoptedStyleSheetIdentity"
            | "setAdoptedStyleSheets"
            | "stylesheetCount"
            | "stylesheetOwner"
            | "stylesheetRuleCount"
            | "stylesheetRuleText"
            | "constructedStylesheetRuleCount"
            | "constructedStylesheetRuleText"
            | "stylesheetInsertRule"
            | "stylesheetDeleteRule"
            | "constructedStylesheetInsertRule"
            | "constructedStylesheetDeleteRule"
    )
}

/// One style-sheet member on the Document / ShadowRoot / element node at
/// arena `index` (the facade has already resolved the receiver wrapper).
pub fn Call(
    document_owner: &RefCell<DOM>,
    index: usize,
    member: &str,
    arguments: &[HostValue],
    invalidate_style: Option<&mut InvalidateStyle>,
    emit_style_sheet: Option<&mut EmitStyleSheet>,
) -> HostResult {
    let owner = document_owner.borrow();
    let document = owner.GetDocument();
    let node = document.Node(index);
    match member {
        // cpp: webapi/dom_bindings.cc:833-846
        "stylesheetConstruct" => {
            if node.Type() != DOMNodeType::kDocument {
                return type_error("CSSStyleSheet constructor requires a Document");
            }
            drop(owner);
            let mut owner = document_owner.borrow_mut();
            let document = owner.GetDocumentMut();
            let sheet = style::ParseCSS("");
            let identity = match document.RegisterConstructedStyleSheet(sheet) {
                Ok(identity) => identity,
                Err(_) => return type_error("Could not construct CSSStyleSheet"),
            };
            host_value(HostValue::Number(identity as f64))
        }
        "stylesheetReplaceSync" => {
            let (Some(HostValue::Number(identity)), Some(HostValue::String(text))) =
                (arguments.first(), arguments.get(1))
            else {
                return type_error("replaceSync requires a constructed sheet and text");
            };
            let raw_identity = *identity;
            let identity = raw_identity as u64;
            if identity == 0 || identity as f64 != raw_identity {
                return type_error("Invalid constructed stylesheet identity");
            }
            let replacement = style::ParseCSS(text);
            drop(owner);
            let mut owner = document_owner.borrow_mut();
            let changed = match owner
                .GetDocumentMut()
                .ReplaceConstructedStyleSheet(identity, replacement)
            {
                Ok(changed) => changed,
                Err(_) => return type_error("Unknown constructed stylesheet"),
            };
            drop(owner);
            if changed {
                if let Some(invalidate) = invalidate_style {
                    invalidate();
                }
            }
            HostResult::default()
        }
        "adoptedStyleSheetCount" | "adoptedStyleSheetIdentity" | "setAdoptedStyleSheets" => {
            if node.Type() != DOMNodeType::kDocument
                && (node.Type() != DOMNodeType::kDocumentFragment
                    || document.ShadowHost(index).is_none())
            {
                return type_error("adoptedStyleSheets requires a Document or ShadowRoot");
            }
            if member == "adoptedStyleSheetCount" {
                return host_value(HostValue::Number(
                    document.AdoptedStyleSheetsForTreeScope(index).len() as f64,
                ));
            }
            if member == "adoptedStyleSheetIdentity" {
                let Some(HostValue::Number(position)) = arguments.first() else {
                    return type_error("adopted stylesheet index is required");
                };
                let sheets = document.AdoptedStyleSheetsForTreeScope(index);
                let position = *position as usize;
                return host_value(HostValue::Number(
                    sheets.get(position).map_or(0, |sheet| sheet.Identity()) as f64,
                ));
            }
            let mut identities = Vec::with_capacity(arguments.len());
            for value in arguments {
                let HostValue::Number(identity) = value else {
                    return type_error("adoptedStyleSheets requires CSSStyleSheet objects");
                };
                let converted = *identity as u64;
                if converted == 0 || converted as f64 != *identity {
                    return type_error("Invalid constructed stylesheet identity");
                }
                identities.push(converted);
            }
            drop(owner);
            let mut owner = document_owner.borrow_mut();
            let changed = match owner
                .GetDocumentMut()
                .SetAdoptedStyleSheets(index, identities)
            {
                Ok(changed) => changed,
                Err(_) => {
                    return type_error("Cannot adopt stylesheet in this tree scope");
                }
            };
            drop(owner);
            if changed {
                if let Some(invalidate) = invalidate_style {
                    invalidate();
                }
            }
            HostResult::default()
        }
        "stylesheetCount" => host_value(HostValue::Number(
            document.StyleSheetsForNode(index).len() as f64,
        )),
        "stylesheetOwner"
        | "stylesheetRuleCount"
        | "stylesheetRuleText"
        | "constructedStylesheetRuleCount"
        | "constructedStylesheetRuleText" => {
            let constructed = member.starts_with("constructed");
            let sheets = document.StyleSheetsForNode(index);
            let Some(HostValue::Number(sheet_index)) = arguments.first() else {
                return host_value(HostValue::Null(Default::default()));
            };
            let sheet = if constructed {
                document.ConstructedStyleSheet(*sheet_index as u64)
            } else {
                (*sheet_index >= 0.0)
                    .then(|| sheets.get(*sheet_index as usize))
                    .flatten()
            };
            let Some(sheet) = sheet else {
                return host_value(HostValue::Null(Default::default()));
            };
            if member == "stylesheetOwner" {
                return host_value(if sheet.owner_node_id != 0 {
                    HostValue::Object(HostObjectRef {
                        id: sheet.owner_node_id,
                    })
                } else {
                    HostValue::Null(Default::default())
                });
            }
            if member.ends_with("RuleCount") {
                return host_value(HostValue::Number(sheet.rules.len() as f64));
            }
            let Some(HostValue::Number(rule_index)) = arguments.get(1) else {
                return host_value(HostValue::String(String::new()));
            };
            if *rule_index < 0.0 || *rule_index >= sheet.rules.len() as f64 {
                return host_value(HostValue::String(String::new()));
            }
            host_value(HostValue::String(RuleCSSText(
                &sheet.rules[*rule_index as usize],
            )))
        }
        // cpp: webapi/dom_bindings.cc:847-869
        "stylesheetInsertRule"
        | "stylesheetDeleteRule"
        | "constructedStylesheetInsertRule"
        | "constructedStylesheetDeleteRule" => {
            let constructed = member.starts_with("constructed");
            let sheets = document.StyleSheetsForNode(index);
            let (Some(HostValue::Number(sheet_index)), Some(HostValue::Number(rule_index))) =
                (arguments.first(), arguments.get(1))
            else {
                return type_error("Invalid stylesheet index");
            };
            if *sheet_index < 0.0 || *rule_index < 0.0 {
                return type_error("Invalid stylesheet index");
            }
            let sheet = if constructed {
                document.ConstructedStyleSheet(*sheet_index as u64)
            } else {
                sheets.get(*sheet_index as usize)
            };
            let Some(sheet) = sheet else {
                return type_error("Invalid stylesheet index");
            };
            if *rule_index > sheet.rules.len() as f64
                || (member.ends_with("DeleteRule") && *rule_index == sheet.rules.len() as f64)
            {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kRangeError,
                    "CSS rule index out of bounds",
                );
            }
            let index = *rule_index as usize;
            let sheet = if member.ends_with("InsertRule") {
                let text = match arguments.get(2) {
                    Some(HostValue::String(text)) => text.as_str(),
                    _ => "",
                };
                style::InsertCSSStyleSheetRule(sheet, index, text)
            } else {
                style::DeleteCSSStyleSheetRule(sheet, index)
            };
            let sheet = match sheet {
                Ok(sheet) => sheet,
                Err(style::CSSStyleSheetRuleMutationError::IndexSize) => {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kRangeError,
                        "CSS rule index out of bounds",
                    );
                }
                Err(style::CSSStyleSheetRuleMutationError::Syntax) => {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kSyntaxError,
                        "Expected one CSS style rule",
                    );
                }
                Err(style::CSSStyleSheetRuleMutationError::MissingTypedBacking) => {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kTypeError,
                        "Stylesheet has no current parsed owner",
                    );
                }
            };
            drop(owner);
            if constructed {
                let mut owner = document_owner.borrow_mut();
                let changed = match owner
                    .GetDocumentMut()
                    .ReplaceConstructedStyleSheet(*sheet_index as u64, sheet)
                {
                    Ok(changed) => changed,
                    Err(_) => return type_error("Unknown constructed stylesheet"),
                };
                drop(owner);
                if changed {
                    if let Some(invalidate) = invalidate_style {
                        invalidate();
                    }
                }
            } else if let Some(emit) = emit_style_sheet {
                emit(sheet);
            }
            host_value(HostValue::Number(index as f64))
        }
        // IsStyleSheetMember gates every call.
        _ => webapi_bindings::host_result::unhandled(),
    }
}

/// The text the CSSOM projection serves as a style rule's cssText
/// (`selector {property:value;...}`).
pub fn RuleCSSText(rule: &cssom::CSSStyleRule) -> String {
    let mut text = rule.selector_text.clone() + " {";
    for declaration in &rule.declarations {
        text.push_str(&declaration.property);
        text.push(':');
        text.push_str(&declaration.value);
        text.push(';');
    }
    text.push('}');
    text
}

/// A CSSStyleSheet a CSS wrapper names: the Document's own sheet list
/// entry or a constructed sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleSheetRef {
    /// `styleSheets[position]` of the Document or ShadowRoot node `scope`
    /// (Document::StyleSheetsForNode).
    TreeScope { scope: usize, position: usize },
    /// A constructed sheet (`new CSSStyleSheet()`), by identity.
    Constructed(u64),
}

/// The live `cssom` owner of `sheet`, if it still exists.
pub fn ResolveStyleSheet(
    document: &dom::Document,
    sheet: StyleSheetRef,
) -> Option<&cssom::CSSStyleSheet> {
    match sheet {
        StyleSheetRef::TreeScope { scope, position } => {
            document.StyleSheetsForNode(scope).get(position)
        }
        StyleSheetRef::Constructed(identity) => document.ConstructedStyleSheet(identity),
    }
}

fn SheetGone() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

/// CSSStyleSheet::insertRule (core/css/css_style_sheet.cc): IndexSizeError
/// past the end, SyntaxError for text that is not one rule, then the
/// mutated sheet replaces the owner (constructed: the Document's registry,
/// then Style invalidation; document-owned: the Page's style owner).
pub fn InsertRule(
    document_owner: &RefCell<DOM>,
    sheet: StyleSheetRef,
    rule: &str,
    index: u32,
    doors: &mut CSSDoors<'_>,
) -> IDLResult<u32> {
    let mutated = {
        let owner = document_owner.borrow();
        let current = ResolveStyleSheet(owner.GetDocument(), sheet).ok_or_else(SheetGone)?;
        let length = current.rules.len();
        if index as usize > length {
            return Err(IDLException::DOM(
                "IndexSizeError",
                format!(
                    "The index provided ({index}) is larger than the maximum index ({length})."
                ),
            ));
        }
        style::InsertCSSStyleSheetRule(current, index as usize, rule)
            .map_err(|error| RuleMutationException(error, rule))?
    };
    CommitRuleMutation(document_owner, sheet, mutated, doors)?;
    Ok(index)
}

/// CSSStyleSheet::deleteRule: IndexSizeError at or past the end.
pub fn DeleteRule(
    document_owner: &RefCell<DOM>,
    sheet: StyleSheetRef,
    index: u32,
    doors: &mut CSSDoors<'_>,
) -> IDLResult<()> {
    let mutated = {
        let owner = document_owner.borrow();
        let current = ResolveStyleSheet(owner.GetDocument(), sheet).ok_or_else(SheetGone)?;
        let length = current.rules.len();
        if index as usize >= length {
            return Err(IDLException::DOM(
                "IndexSizeError",
                format!(
                    "The index provided ({index}) is larger than the maximum index ({}).",
                    length as i64 - 1
                ),
            ));
        }
        style::DeleteCSSStyleSheetRule(current, index as usize)
            .map_err(|error| RuleMutationException(error, ""))?
    };
    CommitRuleMutation(document_owner, sheet, mutated, doors)
}

fn RuleMutationException(error: style::CSSStyleSheetRuleMutationError, rule: &str) -> IDLException {
    match error {
        style::CSSStyleSheetRuleMutationError::IndexSize => {
            IDLException::DOM("IndexSizeError", "The index provided is out of range.")
        }
        style::CSSStyleSheetRuleMutationError::Syntax => {
            IDLException::DOM("SyntaxError", format!("Failed to parse the rule '{rule}'."))
        }
        style::CSSStyleSheetRuleMutationError::MissingTypedBacking => {
            IDLException::TypeError("Stylesheet has no current parsed owner".into())
        }
    }
}

/// CSSStyleSheet::DidMutate for a rule edit: install the mutated sheet.
fn CommitRuleMutation(
    document_owner: &RefCell<DOM>,
    sheet: StyleSheetRef,
    mutated: cssom::CSSStyleSheet,
    doors: &mut CSSDoors<'_>,
) -> IDLResult<()> {
    match sheet {
        StyleSheetRef::Constructed(identity) => {
            ReplaceConstructed(document_owner, identity, mutated, doors)
        }
        StyleSheetRef::TreeScope { .. } => {
            if let Some(emit) = doors.emit_style_sheet.as_deref_mut() {
                emit(mutated);
            }
            Ok(())
        }
    }
}

fn ReplaceConstructed(
    document_owner: &RefCell<DOM>,
    identity: u64,
    replacement: cssom::CSSStyleSheet,
    doors: &mut CSSDoors<'_>,
) -> IDLResult<()> {
    let changed = document_owner
        .borrow_mut()
        .GetDocumentMut()
        .ReplaceConstructedStyleSheet(identity, replacement)
        .map_err(|_| SheetGone())?;
    if changed {
        if let Some(invalidate) = doors.invalidate_style.as_deref_mut() {
            invalidate();
        }
    }
    Ok(())
}

/// CSSStyleSheet::replaceSync: only a constructed sheet; the whole text
/// replaces its rules.
pub fn ReplaceSync(
    document_owner: &RefCell<DOM>,
    sheet: StyleSheetRef,
    text: &str,
    doors: &mut CSSDoors<'_>,
) -> IDLResult<()> {
    let StyleSheetRef::Constructed(identity) = sheet else {
        return Err(IDLException::DOM(
            "NotAllowedError",
            "Can't call replaceSync on non-constructed CSSStyleSheets.",
        ));
    };
    ReplaceConstructed(document_owner, identity, style::ParseCSS(text), doors)
}

/// CSSStyleSheet::Create(Document&, const CSSStyleSheetInit*): a new
/// constructed sheet owned by the Document node `document`, with the
/// init's alternate and disabled flags. Its identity names it afterwards.
pub fn Construct(
    document_owner: &RefCell<DOM>,
    document: usize,
    alternate: bool,
    disabled: bool,
) -> IDLResult<u64> {
    let mut owner = document_owner.borrow_mut();
    if owner.GetDocument().Node(document).Type() != DOMNodeType::kDocument {
        return Err(IDLException::TypeError(
            "CSSStyleSheet constructor requires a Document".into(),
        ));
    }
    let mut sheet = style::ParseCSS("");
    sheet.alternate = alternate;
    sheet.disabled = disabled;
    owner
        .GetDocumentMut()
        .RegisterConstructedStyleSheet(sheet)
        .map_err(|_| IDLException::TypeError("Could not construct CSSStyleSheet".into()))
}

/// What a generated CSSStyleSheet / StyleSheet member runs on: a sheet, or
/// the interface object's constructor on the current Document.
#[derive(Clone, Copy, Debug)]
pub enum SheetTarget {
    Sheet(StyleSheetRef),
    Constructor { document: usize },
}

/// CSSStyleSheet and its StyleSheet members (css_style_sheet.cc,
/// style_sheet.idl) behind the generated `CSSStyleSheetImpl` /
/// `StyleSheetImpl`.
pub struct CSSStyleSheetBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub target: SheetTarget,
}

impl CSSStyleSheetBinding<'_, '_> {
    fn Sheet(&self) -> IDLResult<StyleSheetRef> {
        match self.target {
            SheetTarget::Sheet(sheet) => Ok(sheet),
            SheetTarget::Constructor { .. } => Err(SheetGone()),
        }
    }
    fn Read<T>(&self, read: impl FnOnce(&cssom::CSSStyleSheet) -> T) -> IDLResult<T> {
        let sheet = self.Sheet()?;
        let owner = self.services.document_owner.borrow();
        ResolveStyleSheet(owner.GetDocument(), sheet)
            .map(read)
            .ok_or_else(SheetGone)
    }
    fn RuleCount(&self) -> IDLResult<u32> {
        self.Read(|sheet| sheet.rules.len() as u32)
    }
    /// For the non-throwing getters: the wrapper may outlive its sheet (a
    /// removed <style>), which then reads as detached.
    fn ReadOr<T>(&self, detached: T, read: impl FnOnce(&cssom::CSSStyleSheet) -> T) -> T {
        let SheetTarget::Sheet(sheet) = self.target else {
            return detached;
        };
        let owner = self.services.document_owner.borrow();
        ResolveStyleSheet(owner.GetDocument(), sheet).map_or(detached, read)
    }
}

// The StyleSheet getters and CSSStyleSheet.ownerRule have no
// [RaisesException]: they never fail (webapi_bindings::idl::Finish).
impl StyleSheetImpl for CSSStyleSheetBinding<'_, '_> {
    // CSSStyleSheet::type(): always "text/css".
    fn r#type(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text("text/css".into()))
    }
    // CSSStyleSheet::ownerNode(): the owning <style>/<link>, null for a
    // constructed sheet.
    fn ownerNode(&self) -> IDLResult<Option<HostObjectRef>> {
        if let SheetTarget::Sheet(StyleSheetRef::Constructed(_)) = self.target {
            return Ok(None);
        }
        Ok(self.ReadOr(None, |sheet| {
            (sheet.owner_node_id != 0).then_some(HostObjectRef {
                id: sheet.owner_node_id,
            })
        }))
    }
    // No @import CSSOM: every exposed sheet is top level.
    fn parentStyleSheet(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(None)
    }
    // CSSStyleSheet::title(): null when empty.
    fn title(&self) -> IDLResult<Option<DOMString>> {
        Ok(self.ReadOr(None, |sheet| {
            (!sheet.title.is_empty()).then(|| DOMString::Text(sheet.title.clone()))
        }))
    }
}

impl CSSStyleSheetImpl for CSSStyleSheetBinding<'_, '_> {
    // cpp: third_party/blink/renderer/core/css/css_style_sheet.cc
    // CSSStyleSheet::Create(Document&, const CSSStyleSheetInit*,
    // ExceptionState&). MediaList and baseURL are not projected yet.
    fn Constructor(&mut self, options: CSSStyleSheetInit) -> IDLResult<HostObjectRef> {
        let SheetTarget::Constructor { document } = self.target else {
            return Err(SheetGone());
        };
        let identity = Construct(
            self.services.document_owner,
            document,
            options.alternate,
            options.disabled,
        )?;
        Ok(self
            .services
            .wrappers
            .StyleSheet(StyleSheetRef::Constructed(identity)))
    }
    fn ownerRule(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(None)
    }
    // [SameObject] cssRules: the facade keeps one CSSRuleList wrapper per
    // sheet.
    fn cssRules(&self) -> IDLResult<HostObjectRef> {
        Ok(self.services.wrappers.RuleList(self.Sheet()?))
    }
    fn insertRule(&mut self, rule: DOMString, index: u32) -> IDLResult<u32> {
        let sheet = self.Sheet()?;
        let mut doors = self.services.doors.borrow_mut();
        InsertRule(
            self.services.document_owner,
            sheet,
            &rule.ToText(),
            index,
            &mut doors,
        )
    }
    fn deleteRule(&mut self, index: u32) -> IDLResult<()> {
        let sheet = self.Sheet()?;
        let mut doors = self.services.doors.borrow_mut();
        DeleteRule(self.services.document_owner, sheet, index, &mut doors)
    }
    fn replaceSync(&mut self, text: DOMString) -> IDLResult<()> {
        let sheet = self.Sheet()?;
        let mut doors = self.services.doors.borrow_mut();
        ReplaceSync(self.services.document_owner, sheet, &text.ToText(), &mut doors)
    }
    // cpp: css_style_sheet.cc CSSStyleSheet::replace (Chromium core/css at
    // 6c1d401f, css_style_sheet.cc:556-573): a constructed sheet's text is
    // replaced synchronously (SetText), and the result is
    // ToResolvedPromise(this). The sheet's wrapper is returned; the facade
    // settles the promise with the realm runtime. A non-constructed sheet
    // is NotAllowedError (the generated wrapper rejects with it).
    fn replace(&mut self, text: DOMString) -> IDLResult<HostValue> {
        let sheet = self.Sheet()?;
        if !matches!(sheet, StyleSheetRef::Constructed(_)) {
            return Err(IDLException::DOM(
                "NotAllowedError",
                "Can't call replace on non-constructed CSSStyleSheets.",
            ));
        }
        {
            let mut doors = self.services.doors.borrow_mut();
            ReplaceSync(self.services.document_owner, sheet, &text.ToText(), &mut doors)?;
        }
        Ok(HostValue::Object(self.services.wrappers.StyleSheet(sheet)))
    }
    // CSSStyleSheet::rules() is cssRules().
    fn rules(&self) -> IDLResult<HostObjectRef> {
        self.cssRules()
    }
    // cpp: css_style_sheet.cc CSSStyleSheet::addRule: "selector { style }"
    // through insertRule at `index` (default: the end); always -1.
    fn addRule(
        &mut self,
        selector: DOMString,
        style: DOMString,
        index: Option<u32>,
    ) -> IDLResult<i32> {
        let style = style.ToText();
        let mut text = selector.ToText();
        text.push_str(" { ");
        text.push_str(&style);
        if !style.is_empty() {
            text.push(' ');
        }
        text.push('}');
        let index = match index {
            Some(index) => index,
            None => self.RuleCount()?,
        };
        self.insertRule(DOMString::Text(text), index)?;
        Ok(-1)
    }
    // CSSStyleSheet::removeRule is deleteRule.
    fn removeRule(&mut self, index: u32) -> IDLResult<()> {
        self.deleteRule(index)
    }
}

/// StyleSheetList of a Document or ShadowRoot (core/css/style_sheet_list.cc
/// at 6c1d401f: StyleSheetList::item / length over
/// TreeScope::StyleSheets()) behind the generated `StyleSheetListImpl`. The
/// list is live: each call reads the scope's current sheets.
pub struct StyleSheetListBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub scope: usize,
}

impl StyleSheetListImpl for StyleSheetListBinding<'_, '_> {
    // style_sheet_list.cc:51-56 StyleSheetList::item: null past the end.
    fn item(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        let count = self.length()?;
        Ok((index < count).then(|| {
            self.services.wrappers.StyleSheet(StyleSheetRef::TreeScope {
                scope: self.scope,
                position: index as usize,
            })
        }))
    }
    // style_sheet_list.cc:44-49 StyleSheetList::length.
    fn length(&self) -> IDLResult<u32> {
        let owner = self.services.document_owner.borrow();
        Ok(owner.GetDocument().StyleSheetsForNode(self.scope).len() as u32)
    }
}

/// The constructed sheets adopted by the Document or ShadowRoot node
/// `scope`, in order (TreeScope::EnsureAdoptedStyleSheets, tree_scope.cc:447-454).
pub fn AdoptedStyleSheets(document: &dom::Document, scope: usize) -> Vec<StyleSheetRef> {
    document
        .AdoptedStyleSheetsForTreeScope(scope)
        .iter()
        .map(|sheet| StyleSheetRef::Constructed(sheet.Identity()))
        .collect()
}

/// CSSRuleList of a sheet (core/css/css_rule_list.cc) behind the generated
/// `CSSRuleListImpl`.
pub struct CSSRuleListBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub sheet: StyleSheetRef,
}

impl CSSRuleListImpl for CSSRuleListBinding<'_, '_> {
    fn item(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        let count = self.length()?;
        Ok((index < count).then(|| self.services.wrappers.Rule(self.sheet, index as usize)))
    }
    fn length(&self) -> IDLResult<u32> {
        let owner = self.services.document_owner.borrow();
        Ok(ResolveStyleSheet(owner.GetDocument(), self.sheet)
            .map_or(0, |sheet| sheet.rules.len() as u32))
    }
}

/// One style rule of a sheet (core/css/css_rule.cc, css_style_rule.cc)
/// behind the generated `CSSRuleImpl`.
pub struct CSSRuleBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub sheet: StyleSheetRef,
    pub index: usize,
}

// cpp: core/css/css_style_rule.cc selectorText: the rule's selector list
// serialized (the projected rule keeps its selector text).
impl CSSStyleRuleImpl for CSSRuleBinding<'_, '_> {
    fn selectorText(&self) -> IDLResult<DOMString> {
        let owner = self.services.document_owner.borrow();
        Ok(DOMString::Text(
            ResolveStyleSheet(owner.GetDocument(), self.sheet)
                .and_then(|sheet| sheet.rules.get(self.index))
                .map(|rule| rule.selector_text.trim().to_owned())
                .unwrap_or_default(),
        ))
    }
}

impl CSSRuleImpl for CSSRuleBinding<'_, '_> {
    // The CSSOM projection exposes style rules only (STYLE_RULE).
    fn r#type(&self) -> IDLResult<u16> {
        Ok(1)
    }
    fn cssText(&self) -> IDLResult<DOMString> {
        let owner = self.services.document_owner.borrow();
        Ok(DOMString::Text(
            ResolveStyleSheet(owner.GetDocument(), self.sheet)
                .and_then(|sheet| sheet.rules.get(self.index))
                .map(RuleCSSText)
                .unwrap_or_default(),
        ))
    }
    // CSSRule::setCSSText does nothing (CSSOM: "on setting, do nothing").
    fn setCssText(&mut self, _value: DOMString) -> IDLResult<()> {
        Ok(())
    }
    fn parentRule(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(None)
    }
    fn parentStyleSheet(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(Some(self.services.wrappers.StyleSheet(self.sheet)))
    }
}
