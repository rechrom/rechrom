//! CSSStyleSheet, CSSRuleList, the CSSRule family, MediaList and
//! DocumentOrShadowRoot style-sheet members (Blink core/css/css_style_sheet.cc,
//! css_rule_list.cc, css_rule.cc and its subclasses, media_list.cc,
//! style_sheet_list.cc, core/dom/tree_scope.cc adoptedStyleSheets), moved
//! from the `stylesheet*` / `adoptedStyleSheet*` / `constructedStylesheet*`
//! arms of `DOMJavaScriptBindings::call` in
//! crates/script/webapi/webapi/src/dom_bindings.rs.
//!
//! The sheets themselves are the Document's `cssom` owners; their rules are
//! the StyleSheetContents rule objects `style::cssom_rules` reads in place.
//! A CSSRule wrapper names its rule by its index path from the sheet, as
//! Blink's CSSStyleSheet::item / CSSGroupingRule::Item reach
//! `ChildRules()[index]`, and the wrapper table moves the paths of the
//! existing wrappers when a rule is inserted or deleted before them
//! (child_rule_cssom_wrappers_.insert / EraseAt). Style lifecycle work
//! leaves through `doors::InvalidateStyle` / `doors::EmitStyleSheet`.

use std::cell::RefCell;
use std::rc::Rc;

use dom::persistent_document::DOMNodeType;
use dom::DOM;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue,
};
#[cfg(cssom_editing)]
use javascript::javascript_runtime::JavaScriptExceptionKind;
use style::cssom_rules::{self as rules, CSSOMRule, CSSOMRuleKind, CSSOMRuleMutationError};
use webapi_bindings::host_result::{type_error, unhandled, value as host_value};
use webapi_bindings::named_properties::{NAMED_QUERY, NAMED_SETTER};

use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::bindings::{CSSBindingServices, CSSDoors};
use crate::doors::{EmitStyleSheet, InvalidateStyle};
use crate::idl::{
    CSSConditionRuleImpl, CSSGroupingRuleImpl, CSSImportRuleImpl,
    CSSKeyframeRuleImpl, CSSKeyframesRuleImpl, CSSLayerBlockRuleImpl, CSSLayerStatementRuleImpl,
    CSSMarginRuleImpl, CSSMediaRuleImpl, CSSNamespaceRuleImpl, CSSPageRuleImpl,
    CSSPropertyRuleImpl, CSSRuleImpl, CSSRuleListImpl, CSSScopeRuleImpl,
    CSSStyleDeclarationImpl, CSSStyleRuleImpl, CSSStyleSheetImpl, CSSStyleSheetInit,
    MediaListImpl, StyleSheetImpl, StyleSheetListImpl,
};

/// The deepest rule nesting a CSSRule wrapper names.
pub const MAX_RULE_DEPTH: usize = 16;

/// A rule's index path from its sheet: `[i]` is CSSStyleSheet::item(i),
/// `[i, j]` that rule's CSSGroupingRule::Item(j) (or its nested rule, or
/// its keyframe), and so on. The root path names the sheet itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RulePath {
    len: u8,
    indices: [u32; MAX_RULE_DEPTH],
}

impl RulePath {
    pub const ROOT: Self = Self {
        len: 0,
        indices: [0; MAX_RULE_DEPTH],
    };

    pub fn Indices(&self) -> &[u32] {
        &self.indices[..self.len as usize]
    }

    pub fn Len(&self) -> usize {
        self.len as usize
    }

    pub fn IsRoot(&self) -> bool {
        self.len == 0
    }

    /// The path of child `index` of this rule (or of this sheet).
    pub fn Child(&self, index: usize) -> Option<Self> {
        if self.Len() == MAX_RULE_DEPTH || index > u32::MAX as usize {
            return None;
        }
        let mut child = *self;
        child.indices[child.Len()] = index as u32;
        child.len += 1;
        Some(child)
    }

    /// The parent rule's path (the root for a top-level rule); `None` for
    /// the root.
    pub fn Parent(&self) -> Option<Self> {
        if self.IsRoot() {
            return None;
        }
        let mut parent = *self;
        parent.len -= 1;
        parent.indices[parent.Len()] = 0;
        Some(parent)
    }

    /// The index of this rule in its parent's list.
    pub fn Last(&self) -> Option<usize> {
        self.Indices().last().map(|index| *index as usize)
    }

    /// Whether `ancestor`'s indices are a proper prefix of this path.
    pub fn IsBelow(&self, ancestor: &Self) -> bool {
        self.Len() > ancestor.Len() && self.Indices()[..ancestor.Len()] == *ancestor.Indices()
    }

    /// This path with the index at `depth` replaced.
    pub fn WithIndexAt(&self, depth: usize, index: u32) -> Self {
        let mut path = *self;
        path.indices[depth] = index;
        path
    }
}

/// A CSSStyleSheet a CSS wrapper names: the Document's own sheet list
/// entry, a constructed sheet, or a sheet an @import rule loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleSheetRef {
    /// `styleSheets[position]` of the Document or ShadowRoot node `scope`
    /// (Document::StyleSheetsForNode).
    TreeScope { scope: usize, position: usize },
    /// A constructed sheet (`new CSSStyleSheet()`), by identity.
    Constructed(u64),
    /// CSSImportRule::styleSheet: the sheet of `styleSheets[position]` of
    /// `scope` reached through the top-level @import rules at `imports`
    /// (one index per nested sheet).
    Imported { scope: usize, position: usize, imports: RulePath },
}

impl StyleSheetRef {
    /// The Document-owned sheet whose source holds this sheet's rules.
    fn Root(self) -> Self {
        match self {
            Self::Imported { scope, position, .. } => Self::TreeScope { scope, position },
            sheet => sheet,
        }
    }

    fn Imports(self) -> RulePath {
        match self {
            Self::Imported { imports, .. } => imports,
            _ => RulePath::ROOT,
        }
    }

    pub fn IsImported(self) -> bool {
        matches!(self, Self::Imported { .. })
    }

    /// The sheet the top-level @import rule `index` of this sheet loaded.
    pub fn ImportedBy(self, index: usize) -> Option<Self> {
        match self {
            Self::TreeScope { scope, position } => Some(Self::Imported {
                scope,
                position,
                imports: RulePath::ROOT.Child(index)?,
            }),
            Self::Imported {
                scope,
                position,
                imports,
            } => Some(Self::Imported {
                scope,
                position,
                imports: imports.Child(index)?,
            }),
            // A constructed sheet holds no @import rule.
            Self::Constructed(_) => None,
        }
    }

    /// The sheet that holds this imported sheet's @import rule, and that
    /// rule's index (CSSStyleSheet::ownerRule's parentStyleSheet).
    pub fn ImportOwner(self) -> Option<(Self, usize)> {
        let Self::Imported {
            scope,
            position,
            imports,
        } = self
        else {
            return None;
        };
        let index = imports.Last()?;
        let parent = imports.Parent()?;
        let owner = if parent.IsRoot() {
            Self::TreeScope { scope, position }
        } else {
            Self::Imported {
                scope,
                position,
                imports: parent,
            }
        };
        Some((owner, index))
    }
}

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
    ) || cfg!(cssom_editing) && matches!(
        member,
        "stylesheetInsertRule"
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
    _emit_style_sheet: Option<&mut EmitStyleSheet>,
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
            let sheet = style::mutation::ParseCSSIn("", document.StyleSheetAllocators());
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
            let (replacement, _) = rules::ParseConstructedStyleSheetIn(
                text, owner.GetDocument().StyleSheetAllocators(),
            );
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
            let Some(contents) = rules::SheetContents(sheet, &[]) else {
                return host_value(HostValue::Number(0.0));
            };
            if member.ends_with("RuleCount") {
                return host_value(HostValue::Number(rules::RuleCount(&contents) as f64));
            }
            let Some(HostValue::Number(rule_index)) = arguments.get(1) else {
                return host_value(HostValue::String(String::new()));
            };
            if *rule_index < 0.0 {
                return host_value(HostValue::String(String::new()));
            }
            host_value(HostValue::String(
                rules::RuleAt(&contents, &[*rule_index as u32])
                    .map(|rule| rule.CssText())
                    .unwrap_or_default(),
            ))
        }
        // cpp: webapi/dom_bindings.cc:847-869
        #[cfg(cssom_editing)]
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
            let index = *rule_index as usize;
            let mut edited = sheet.clone();
            let edit = if member.ends_with("InsertRule") {
                let text = match arguments.get(2) {
                    Some(HostValue::String(text)) => text.as_str(),
                    _ => "",
                };
                rules::InsertRule(&mut edited, &[], index, text, constructed)
            } else {
                rules::DeleteRule(&mut edited, &[], index)
            };
            let sheet = match edit.map(|_| rules::MaterializeLiveEdits(&edited)) {
                Ok(Some(sheet)) => sheet,
                Ok(None) => return host_value(HostValue::Number(index as f64)),
                Err(CSSOMRuleMutationError::IndexSize) => {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kRangeError,
                        "CSS rule index out of bounds",
                    );
                }
                Err(CSSOMRuleMutationError::Syntax) => {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kSyntaxError,
                        "Expected one CSS rule",
                    );
                }
                Err(_) => {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kTypeError,
                        "The rule cannot be changed",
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
            } else if let Some(emit) = _emit_style_sheet {
                emit(sheet);
            }
            host_value(HostValue::Number(index as f64))
        }
        // IsStyleSheetMember gates every call.
        _ => webapi_bindings::host_result::unhandled(),
    }
}

/// The live `cssom` owner of `sheet`'s source (an imported sheet's is the
/// Document-owned sheet that imports it), if it still exists.
pub fn ResolveStyleSheet(
    document: &dom::Document,
    sheet: StyleSheetRef,
) -> Option<&cssom::CSSStyleSheet> {
    match sheet.Root() {
        StyleSheetRef::TreeScope { scope, position } => {
            document.StyleSheetsForNode(scope).get(position)
        }
        StyleSheetRef::Constructed(identity) => document.ConstructedStyleSheet(identity),
        StyleSheetRef::Imported { .. } => None,
    }
}

/// The StyleSheetContents of `sheet` (CSSStyleSheet::Contents()).
pub fn SheetContents(
    document: &dom::Document,
    sheet: StyleSheetRef,
) -> Option<Rc<rules::StyleSheetContents>> {
    rules::SheetContents(ResolveStyleSheet(document, sheet)?, sheet.Imports().Indices())
}

fn SheetGone() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

/// The DOMException Blink throws for a rule mutation failure.
fn RuleMutationException(error: CSSOMRuleMutationError, text: &str) -> IDLException {
    match error {
        CSSOMRuleMutationError::IndexSize => {
            IDLException::DOM("IndexSizeError", "The index provided is out of range.")
        }
        CSSOMRuleMutationError::Syntax => {
            IDLException::DOM("SyntaxError", format!("Failed to parse the rule '{text}'."))
        }
        CSSOMRuleMutationError::HierarchyRequest => {
            IDLException::DOM("HierarchyRequestError", "Failed to insert the rule.")
        }
        CSSOMRuleMutationError::InvalidState => {
            IDLException::DOM("InvalidStateError", "Failed to change the rule.")
        }
        CSSOMRuleMutationError::NotFound => {
            IDLException::DOM("NotFoundError", format!("Failed to delete '{text}'."))
        }
        CSSOMRuleMutationError::NotSupported => {
            IDLException::DOM("NotSupportedError", "This rule cannot be changed.")
        }
    }
}

/// CSSStyleSheet::insertRule (core/css/css_style_sheet.cc): IndexSizeError
/// past the end, SyntaxError for text that is not one rule,
/// HierarchyRequestError where StyleSheetContents::WrapperInsertRule
/// refuses it; then the mutated sheet replaces the owner (constructed: the
/// Document's registry, then Style invalidation; document-owned: the Page's
/// style owner).
#[cfg(cssom_editing)]
pub fn InsertRule(
    document_owner: &RefCell<DOM>,
    sheet: StyleSheetRef,
    rule: &str,
    index: u32,
    doors: &mut CSSDoors<'_>,
) -> IDLResult<u32> {
    let length = {
        let owner = document_owner.borrow();
        SheetContents(owner.GetDocument(), sheet).map_or(0, |contents| rules::RuleCount(&contents))
    };
    if index as usize > length {
        return Err(IDLException::DOM(
            "IndexSizeError",
            format!("The index provided ({index}) is larger than the maximum index ({length})."),
        ));
    }
    let constructed = matches!(sheet, StyleSheetRef::Constructed(_));
    ApplyRuleEdit(document_owner, doors, sheet, rule, |current| {
        rules::InsertRule(current, &[], index as usize, rule, constructed)
    })?;
    Ok(index)
}

/// CSSStyleSheet::deleteRule: IndexSizeError at or past the end.
#[cfg(cssom_editing)]
pub fn DeleteRule(
    document_owner: &RefCell<DOM>,
    sheet: StyleSheetRef,
    index: u32,
    doors: &mut CSSDoors<'_>,
) -> IDLResult<()> {
    let length = {
        let owner = document_owner.borrow();
        SheetContents(owner.GetDocument(), sheet).map_or(0, |contents| rules::RuleCount(&contents))
    };
    if index as usize >= length {
        return Err(IDLException::DOM(
            "IndexSizeError",
            if length == 0 {
                "Style sheet is empty (length 0).".to_owned()
            } else {
                format!(
                    "The index provided ({index}) is larger than the maximum index ({}).",
                    length - 1
                )
            },
        ));
    }
    ApplyRuleEdit(document_owner, doors, sheet, "", |current| {
        rules::DeleteRule(current, &[], index as usize)
    })?;
    Ok(())
}

/// The Document's own `cssom` owner of `sheet`'s source, for an in-place
/// rule edit.
fn ResolveStyleSheetMut(
    document: &mut dom::Document,
    sheet: StyleSheetRef,
) -> Option<&mut cssom::CSSStyleSheet> {
    match sheet.Root() {
        StyleSheetRef::TreeScope { scope, position } => {
            document.StyleSheetsForNodeMut(scope).get_mut(position)
        }
        StyleSheetRef::Constructed(identity) => document.ConstructedStyleSheetMut(identity),
        StyleSheetRef::Imported { .. } => None,
    }
}

/// One rule edit on `sheet` (CSSStyleSheet::RuleMutationScope): the edit
/// changes the sheet's contents in place (`style::cssom_rules`), then
/// CSSStyleSheet::DidMutate marks the active sheets dirty
/// (Document::MarkCSSOMEditsPending, the `invalidate_style` door); the next
/// style update commits every edit made since at once. An edit that adds,
/// changes or removes an @font-face or @import rule is committed at once,
/// so the Document's resources follow the sheet. `Ok(false)` when the edit
/// changed nothing.
fn ApplyRuleEdit(
    document_owner: &RefCell<DOM>,
    doors: &mut CSSDoors<'_>,
    sheet: StyleSheetRef,
    text: &str,
    change: impl FnOnce(&mut cssom::CSSStyleSheet) -> Result<rules::CSSOMRuleEdit, CSSOMRuleMutationError>,
) -> IDLResult<bool> {
    // Rule declarations share their prototype with writable inline style.
    // Reject every write, including named properties, before borrowing DOM.
    if !cfg!(cssom_editing) {
        return Err(IDLException::DOM("NoModificationAllowedError", "The rule is read-only."));
    }
    if sheet.IsImported() {
        return Err(RuleMutationException(CSSOMRuleMutationError::NotSupported, text));
    }
    let (edit, committed) = {
        let mut owner = document_owner.borrow_mut();
        let document = owner.GetDocumentMut();
        let current = ResolveStyleSheetMut(document, sheet).ok_or_else(SheetGone)?;
        let edit = change(current).map_err(|error| RuleMutationException(error, text))?;
        let committed = if edit.changed && edit.needs_resources {
            rules::MaterializeLiveEdits(current)
        } else {
            None
        };
        if edit.changed {
            document.MarkCSSOMEditsPending();
        }
        (edit, committed)
    };
    if !edit.changed {
        return Ok(false);
    }
    match committed {
        Some(committed) => CommitRuleMutation(document_owner, sheet, committed, doors)?,
        // StyleEngine::SetNeedsActiveStyleUpdate.
        None => {
            if let Some(invalidate) = doors.invalidate_style.as_deref_mut() {
                invalidate();
            }
        }
    }
    Ok(true)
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
            if mutated.owner_node_id != 0 {
                if let Some(emit) = doors.emit_style_sheet.as_deref_mut() {
                    emit(mutated);
                }
            }
            Ok(())
        }
        StyleSheetRef::Imported { .. } => Err(RuleMutationException(
            CSSOMRuleMutationError::NotSupported,
            "",
        )),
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
    // replaceSync drops @import rules (kDisallowImportRules).
    let (sheet, _dropped_imports) = rules::ParseConstructedStyleSheetIn(
        text, document_owner.borrow().GetDocument().StyleSheetAllocators(),
    );
    ReplaceConstructed(document_owner, identity, sheet, doors)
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
    let mut sheet = style::mutation::ParseCSSIn("", owner.GetDocument().StyleSheetAllocators());
    sheet.alternate = alternate;
    sheet.disabled = disabled;
    owner
        .GetDocumentMut()
        .RegisterConstructedStyleSheet(sheet)
        .map_err(|_| IDLException::TypeError("Could not construct CSSStyleSheet".into()))
}

/// The rule at `path` of `sheet`, read in place.
fn RuleOf(services: &CSSBindingServices<'_>, sheet: StyleSheetRef, path: RulePath) -> Option<CSSOMRule> {
    let contents = {
        let owner = services.document_owner.borrow();
        SheetContents(owner.GetDocument(), sheet)?
    };
    rules::RuleAt(&contents, path.Indices())
}

/// The wrapper of the rule at `path` (CSSRule wrappers are created lazily,
/// one per rule: StyleRuleBase::CreateCSSOMWrapper).
fn RuleWrapper(
    services: &CSSBindingServices<'_>,
    sheet: StyleSheetRef,
    path: RulePath,
) -> Option<HostObjectRef> {
    let rule = RuleOf(services, sheet, path)?;
    Some(services.wrappers.Rule(sheet, path, rule.Kind()))
}

/// One rule edit on `sheet` through the binding's doors (ApplyRuleEdit).
fn MutateSheet(
    services: &CSSBindingServices<'_>,
    sheet: StyleSheetRef,
    text: &str,
    change: impl FnOnce(&mut cssom::CSSStyleSheet) -> Result<rules::CSSOMRuleEdit, CSSOMRuleMutationError>,
) -> IDLResult<bool> {
    let mut doors = services.doors.borrow_mut();
    ApplyRuleEdit(services.document_owner, &mut doors, sheet, text, change)
}

/// CSSGroupingRule::insertRule / CSSStyleRule::insertRule
/// (css_grouping_rule.cc ParseRuleForInsert) on the rule at `parent`.
#[cfg(cssom_editing)]
fn InsertChildRule(
    services: &CSSBindingServices<'_>,
    sheet: StyleSheetRef,
    parent: RulePath,
    rule: &str,
    index: u32,
) -> IDLResult<u32> {
    MutateSheet(services, sheet, rule, |current| {
        rules::InsertRule(current, parent.Indices(), index as usize, rule, false)
    })?;
    services.wrappers.RulesMoved(sheet, parent, index as usize, true);
    Ok(index)
}

/// CSSGroupingRule::deleteRule / CSSStyleRule::deleteRule.
#[cfg(cssom_editing)]
fn DeleteChildRule(
    services: &CSSBindingServices<'_>,
    sheet: StyleSheetRef,
    parent: RulePath,
    index: u32,
) -> IDLResult<()> {
    MutateSheet(services, sheet, "", |current| {
        rules::DeleteRule(current, parent.Indices(), index as usize)
    })?;
    services.wrappers.RulesMoved(sheet, parent, index as usize, false);
    Ok(())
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
    /// CSSStyleSheet::length (StyleSheetContents::RuleCount).
    #[cfg(cssom_editing)]
    fn RuleCount(&self) -> IDLResult<u32> {
        let sheet = self.Sheet()?;
        let owner = self.services.document_owner.borrow();
        SheetContents(owner.GetDocument(), sheet)
            .map(|contents| rules::RuleCount(&contents) as u32)
            .ok_or_else(SheetGone)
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
    // constructed or an imported sheet.
    fn ownerNode(&self) -> IDLResult<Option<HostObjectRef>> {
        if let SheetTarget::Sheet(StyleSheetRef::Constructed(_) | StyleSheetRef::Imported { .. }) =
            self.target
        {
            return Ok(None);
        }
        Ok(self.ReadOr(None, |sheet| {
            (sheet.owner_node_id != 0).then_some(HostObjectRef {
                id: sheet.owner_node_id,
            })
        }))
    }
    // StyleSheet::parentStyleSheet: the importing sheet of an imported
    // sheet (its owner rule's parentStyleSheet), null otherwise.
    fn parentStyleSheet(&self) -> IDLResult<Option<HostObjectRef>> {
        let SheetTarget::Sheet(sheet) = self.target else {
            return Ok(None);
        };
        Ok(sheet
            .ImportOwner()
            .map(|(owner, _)| self.services.wrappers.StyleSheet(owner)))
    }
    // CSSStyleSheet::title(): null when empty (an imported sheet has none).
    fn title(&self) -> IDLResult<Option<DOMString>> {
        if let SheetTarget::Sheet(StyleSheetRef::Imported { .. }) = self.target {
            return Ok(None);
        }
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
    // CSSStyleSheet::ownerRule: the @import rule that loaded an imported
    // sheet, null otherwise.
    fn ownerRule(&self) -> IDLResult<Option<HostObjectRef>> {
        let SheetTarget::Sheet(sheet) = self.target else {
            return Ok(None);
        };
        Ok(sheet.ImportOwner().and_then(|(owner, index)| {
            RuleWrapper(self.services, owner, RulePath::ROOT.Child(index)?)
        }))
    }
    // [SameObject] cssRules: the facade keeps one CSSRuleList wrapper per
    // sheet.
    fn cssRules(&self) -> IDLResult<HostObjectRef> {
        Ok(self.services.wrappers.RuleList(self.Sheet()?, RulePath::ROOT))
    }
    #[cfg(cssom_editing)]
    fn insertRule(&mut self, rule: DOMString, index: u32) -> IDLResult<u32> {
        let sheet = self.Sheet()?;
        let inserted = {
            let mut doors = self.services.doors.borrow_mut();
            InsertRule(
                self.services.document_owner,
                sheet,
                &rule.ToText(),
                index,
                &mut doors,
            )?
        };
        // child_rule_cssom_wrappers_.insert(index, nullptr).
        self.services.wrappers.RulesMoved(sheet, RulePath::ROOT, inserted as usize, true);
        Ok(inserted)
    }
    #[cfg(cssom_editing)]
    fn deleteRule(&mut self, index: u32) -> IDLResult<()> {
        let sheet = self.Sheet()?;
        {
            let mut doors = self.services.doors.borrow_mut();
            DeleteRule(self.services.document_owner, sheet, index, &mut doors)?;
        }
        self.services.wrappers.RulesMoved(sheet, RulePath::ROOT, index as usize, false);
        Ok(())
    }
    fn replaceSync(&mut self, text: DOMString) -> IDLResult<()> {
        let sheet = self.Sheet()?;
        {
            let mut doors = self.services.doors.borrow_mut();
            ReplaceSync(self.services.document_owner, sheet, &text.ToText(), &mut doors)?;
        }
        // CSSStyleSheet::SetText clears child_rule_cssom_wrappers_.
        self.services.wrappers.RulesReplaced(sheet);
        Ok(())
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
        self.services.wrappers.RulesReplaced(sheet);
        Ok(HostValue::Object(self.services.wrappers.StyleSheet(sheet)))
    }
    // CSSStyleSheet::rules() is cssRules().
    fn rules(&self) -> IDLResult<HostObjectRef> {
        self.cssRules()
    }
    // cpp: css_style_sheet.cc CSSStyleSheet::addRule: "selector { style }"
    // through insertRule at `index` (default: the end); always -1.
    #[cfg(cssom_editing)]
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
    #[cfg(cssom_editing)]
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
        let mut owner = self.services.document_owner.borrow_mut();
        let document = owner.GetDocumentMut();
        let positions = document.StyleSheetListPositions(self.scope);
        Ok(positions.get(index as usize).map(|&position| {
            document.DidWrapStyleSheet(position);
            self.services.wrappers.StyleSheet(StyleSheetRef::TreeScope {
                scope: document.Root(),
                position,
            })
        }))
    }
    // style_sheet_list.cc:44-49 StyleSheetList::length.
    fn length(&self) -> IDLResult<u32> {
        let owner = self.services.document_owner.borrow();
        Ok(owner.GetDocument().StyleSheetListPositions(self.scope).len() as u32)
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

/// A CSSRuleList (core/css/css_rule_list.cc LiveCSSRuleList) behind the
/// generated `CSSRuleListImpl`: the rules of a sheet (`parent` is the root)
/// or the child rules of the rule at `parent` (CSSGroupingRule,
/// CSSStyleRule, CSSKeyframesRule cssRules). Live: each call reads the
/// current rules.
pub struct CSSRuleListBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub sheet: StyleSheetRef,
    pub parent: RulePath,
}

impl CSSRuleListBinding<'_, '_> {
    fn Count(&self) -> usize {
        let contents = {
            let owner = self.services.document_owner.borrow();
            SheetContents(owner.GetDocument(), self.sheet)
        };
        let Some(contents) = contents else {
            return 0;
        };
        if self.parent.IsRoot() {
            return rules::RuleCount(&contents);
        }
        rules::RuleAt(&contents, self.parent.Indices())
            .and_then(|rule| rule.ChildCount())
            .unwrap_or(0)
    }
}

impl CSSRuleListImpl for CSSRuleListBinding<'_, '_> {
    // LiveCSSRuleList::item -> CSSStyleSheet::item / CSSGroupingRule::Item:
    // null past the end.
    fn item(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        if index as usize >= self.Count() {
            return Ok(None);
        }
        Ok(self
            .parent
            .Child(index as usize)
            .and_then(|path| RuleWrapper(self.services, self.sheet, path)))
    }
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Count() as u32)
    }
}

/// One rule of a sheet (core/css/css_rule.cc and its subclasses) behind the
/// generated CSSRule interfaces: `kind` is the rule class its wrapper was
/// created for (StyleRuleBase::CreateCSSOMWrapper).
pub struct CSSRuleBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub sheet: StyleSheetRef,
    pub path: RulePath,
    pub kind: CSSOMRuleKind,
}

impl CSSRuleBinding<'_, '_> {
    /// The wrapped rule, while it is still the rule at its path.
    fn Rule(&self) -> Option<CSSOMRule> {
        RuleOf(self.services, self.sheet, self.path).filter(|rule| rule.Kind() == self.kind)
    }

    fn Read<T: Default>(&self, read: impl FnOnce(&CSSOMRule) -> Option<T>) -> T {
        self.Rule().and_then(|rule| read(&rule)).unwrap_or_default()
    }

    fn ReadText(&self, read: impl FnOnce(&CSSOMRule) -> Option<String>) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Read(read)))
    }

    fn ReadOptionalText(
        &self,
        read: impl FnOnce(&CSSOMRule) -> Option<Option<String>>,
    ) -> IDLResult<Option<DOMString>> {
        Ok(self.Read(read).map(DOMString::Text))
    }

    /// A mutation on this rule that Blink applies without an exception: a
    /// change that does not apply leaves the sheet as it is.
    #[cfg(cssom_editing)]
    fn QuietMutate(
        &self,
        change: impl FnOnce(&mut cssom::CSSStyleSheet, &[u32]) -> Result<rules::CSSOMRuleEdit, CSSOMRuleMutationError>,
    ) {
        if self.Rule().is_none() {
            return;
        }
        let path = self.path;
        let _ = MutateSheet(self.services, self.sheet, "", |current| change(current, path.Indices()));
    }

    fn ChildRules(&self) -> HostObjectRef {
        self.services.wrappers.RuleList(self.sheet, self.path)
    }

    #[cfg(cssom_editing)]
    fn InsertChild(&self, rule: DOMString, index: u32) -> IDLResult<u32> {
        if self.Rule().is_none() {
            return Err(SheetGone());
        }
        InsertChildRule(self.services, self.sheet, self.path, &rule.ToText(), index)
    }

    #[cfg(cssom_editing)]
    fn DeleteChild(&self, index: u32) -> IDLResult<()> {
        let count = self.Rule().and_then(|rule| rule.ChildCount()).ok_or_else(SheetGone)?;
        if index as usize >= count {
            return Err(IDLException::DOM(
                "IndexSizeError",
                format!("the index {index} is greated than the length of the rule list."),
            ));
        }
        DeleteChildRule(self.services, self.sheet, self.path, index)
    }

    fn Media(&self) -> HostObjectRef {
        self.services.wrappers.MediaList(self.sheet, self.path)
    }

    #[cfg(cssom_editing)]
    fn SetSelector(&self, value: DOMString) {
        let text = value.ToText();
        self.QuietMutate(|current, path| rules::SetSelectorText(current, path, &text));
    }
}

impl CSSRuleImpl for CSSRuleBinding<'_, '_> {
    // CSSRule::type(): STYLE_RULE ... SUPPORTS_RULE, 0 for newer classes.
    fn r#type(&self) -> IDLResult<u16> {
        Ok(self.Read(|rule| Some(rule.Type())))
    }
    // Each subclass's cssText (css_style_rule.cc, css_media_rule.cc, ...).
    fn cssText(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| Some(rule.CssText()))
    }
    // CSSRule::setCSSText does nothing (CSSOM: "on setting, do nothing").
    #[cfg(cssom_editing)]
    fn setCssText(&mut self, _value: DOMString) -> IDLResult<()> {
        Ok(())
    }
    // CSSRule::parentRule: the enclosing grouping, style or keyframes rule.
    fn parentRule(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .path
            .Parent()
            .filter(|parent| !parent.IsRoot())
            .and_then(|parent| RuleWrapper(self.services, self.sheet, parent)))
    }
    // CSSRule::parentStyleSheet: the sheet of the rule (a nested rule's
    // through its parent rule).
    fn parentStyleSheet(&self) -> IDLResult<Option<HostObjectRef>> {
        if self.Rule().is_none() {
            return Ok(None);
        }
        Ok(Some(self.services.wrappers.StyleSheet(self.sheet)))
    }
}

impl CSSGroupingRuleImpl for CSSRuleBinding<'_, '_> {
    // [SameObject] CSSGroupingRule::cssRules (LiveCSSRuleList).
    fn cssRules(&self) -> IDLResult<HostObjectRef> {
        Ok(self.ChildRules())
    }
    // css_grouping_rule.cc CSSGroupingRule::insertRule.
    #[cfg(cssom_editing)]
    fn insertRule(&mut self, rule: DOMString, index: u32) -> IDLResult<u32> {
        self.InsertChild(rule, index)
    }
    // css_grouping_rule.cc CSSGroupingRule::deleteRule.
    #[cfg(cssom_editing)]
    fn deleteRule(&mut self, index: u32) -> IDLResult<()> {
        self.DeleteChild(index)
    }
}

impl CSSConditionRuleImpl for CSSRuleBinding<'_, '_> {
    // CSSConditionRule::conditionText (ConditionTextInternal).
    fn conditionText(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.ConditionText())
    }
}

impl CSSMediaRuleImpl for CSSRuleBinding<'_, '_> {
    // [SameObject] CSSMediaRule::media.
    fn media(&self) -> IDLResult<HostObjectRef> {
        Ok(self.Media())
    }
}

#[cfg(css_container_queries)]
impl crate::idl::CSSContainerRuleImpl for CSSRuleBinding<'_, '_> {
    fn containerName(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.ContainerName())
    }
    fn containerQuery(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.ContainerQuery())
    }
}

impl CSSStyleRuleImpl for CSSRuleBinding<'_, '_> {
    // CSSStyleRule::selectorText (StyleRule::SelectorsText).
    fn selectorText(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.SelectorText())
    }
    // CSSStyleRule::setSelectorText: a selector list that does not parse
    // leaves the rule unchanged.
    #[cfg(cssom_editing)]
    fn setSelectorText(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetSelector(value);
        Ok(())
    }
    // [SameObject] CSSStyleRule::cssRules (CSS nesting).
    fn cssRules(&self) -> IDLResult<HostObjectRef> {
        Ok(self.ChildRules())
    }
    // CSSStyleRule::insertRule: ParseRuleForInsert in the rule's nesting
    // context.
    #[cfg(cssom_editing)]
    fn insertRule(&mut self, rule: DOMString, index: u32) -> IDLResult<u32> {
        self.InsertChild(rule, index)
    }
    #[cfg(cssom_editing)]
    fn deleteRule(&mut self, index: u32) -> IDLResult<()> {
        self.DeleteChild(index)
    }
}

impl CSSImportRuleImpl for CSSRuleBinding<'_, '_> {
    fn href(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.Href())
    }
    fn media(&self) -> IDLResult<HostObjectRef> {
        Ok(self.Media())
    }
    // CSSImportRule::styleSheet: null until the imported sheet loaded.
    fn styleSheet(&self) -> IDLResult<Option<HostObjectRef>> {
        let loaded = self.Read(|rule| Some(rule.ImportHasStyleSheet()));
        if !loaded || self.path.Len() != 1 {
            return Ok(None);
        }
        Ok(self
            .sheet
            .ImportedBy(self.path.Last().unwrap_or_default())
            .map(|sheet| self.services.wrappers.StyleSheet(sheet)))
    }
    fn layerName(&self) -> IDLResult<Option<DOMString>> {
        self.ReadOptionalText(|rule| rule.ImportLayerName())
    }
    fn supportsText(&self) -> IDLResult<Option<DOMString>> {
        self.ReadOptionalText(|rule| rule.ImportSupportsText())
    }
}

impl CSSKeyframesRuleImpl for CSSRuleBinding<'_, '_> {
    fn name(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.Name())
    }
    // CSSKeyframesRule::setName.
    #[cfg(cssom_editing)]
    fn setName(&mut self, value: DOMString) -> IDLResult<()> {
        let name = value.ToText();
        self.QuietMutate(|current, path| rules::SetKeyframesName(current, path, &name));
        Ok(())
    }
    fn cssRules(&self) -> IDLResult<HostObjectRef> {
        Ok(self.ChildRules())
    }
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Read(|rule| rule.ChildCount()) as u32)
    }
    // CSSKeyframesRule::appendRule: a keyframe that does not parse is
    // ignored.
    #[cfg(cssom_editing)]
    fn appendRule(&mut self, rule: DOMString) -> IDLResult<()> {
        let text = rule.ToText();
        self.QuietMutate(|current, path| rules::AppendKeyframe(current, path, &text));
        Ok(())
    }
    // CSSKeyframesRule::deleteRule(select): the keyframe FindKeyframeIndex
    // selects; its wrapper leaves the list.
    #[cfg(cssom_editing)]
    fn deleteRule(&mut self, select: DOMString) -> IDLResult<()> {
        let key = select.ToText();
        let Some(index) = self.KeyframeIndex(&key) else {
            return Ok(());
        };
        let path = self.path;
        let changed = MutateSheet(self.services, self.sheet, "", |current| {
            rules::DeleteKeyframe(current, path.Indices(), &key)
        })
        .unwrap_or(false);
        if changed {
            self.services.wrappers.RulesMoved(self.sheet, self.path, index, false);
        }
        Ok(())
    }
    // CSSKeyframesRule::findRule.
    fn findRule(&mut self, select: DOMString) -> IDLResult<Option<HostObjectRef>> {
        let key = select.ToText();
        Ok(self
            .KeyframeIndex(&key)
            .and_then(|index| self.path.Child(index))
            .and_then(|path| RuleWrapper(self.services, self.sheet, path)))
    }
}

impl CSSRuleBinding<'_, '_> {
    // StyleRuleKeyframes::FindKeyframeIndex.
    fn KeyframeIndex(&self, key: &str) -> Option<usize> {
        let contents = {
            let owner = self.services.document_owner.borrow();
            SheetContents(owner.GetDocument(), self.sheet)?
        };
        let rule = rules::RuleAt(&contents, self.path.Indices())?;
        rule.FindKeyframe(&contents, key)
    }
}

impl CSSKeyframeRuleImpl for CSSRuleBinding<'_, '_> {
    fn keyText(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.KeyText())
    }
    // CSSKeyframeRule::setKeyText: SyntaxError for a key list that does not
    // parse.
    #[cfg(cssom_editing)]
    fn setKeyText(&mut self, value: DOMString) -> IDLResult<()> {
        let text = value.ToText();
        if self.Rule().is_none() {
            return Ok(());
        }
        let path = self.path;
        MutateSheet(self.services, self.sheet, &text, |current| {
            rules::SetKeyText(current, path.Indices(), &text)
        })
        .map_err(|error| match error.AsDOM() {
            Some(("SyntaxError", _)) => IDLException::DOM(
                "SyntaxError",
                format!("The key '{text}' is invalid and cannot be parsed"),
            ),
            _ => error,
        })?;
        Ok(())
    }
}

impl CSSNamespaceRuleImpl for CSSRuleBinding<'_, '_> {
    fn namespaceURI(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.NamespaceURI())
    }
    fn prefix(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.NamespacePrefix())
    }
}

impl CSSPageRuleImpl for CSSRuleBinding<'_, '_> {
    fn selectorText(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.SelectorText())
    }
    // CSSPageRule::setSelectorText: an invalid page selector is ignored.
    #[cfg(cssom_editing)]
    fn setSelectorText(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetSelector(value);
        Ok(())
    }
}

impl CSSMarginRuleImpl for CSSRuleBinding<'_, '_> {
    fn name(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.Name())
    }
}

impl CSSLayerBlockRuleImpl for CSSRuleBinding<'_, '_> {
    fn name(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.Name())
    }
}

impl CSSLayerStatementRuleImpl for CSSRuleBinding<'_, '_> {
    fn nameList(&self) -> IDLResult<Vec<DOMString>> {
        Ok(self
            .Read(|rule| rule.LayerNameList())
            .into_iter()
            .map(DOMString::Text)
            .collect())
    }
}

impl CSSPropertyRuleImpl for CSSRuleBinding<'_, '_> {
    fn name(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.Name())
    }
    fn syntax(&self) -> IDLResult<DOMString> {
        self.ReadText(|rule| rule.PropertySyntax().flatten())
    }
    fn inherits(&self) -> IDLResult<bool> {
        Ok(self.Read(|rule| rule.PropertyInherits()))
    }
    fn initialValue(&self) -> IDLResult<Option<DOMString>> {
        self.ReadOptionalText(|rule| rule.PropertyInitialValue())
    }
}

impl CSSScopeRuleImpl for CSSRuleBinding<'_, '_> {
    fn start(&self) -> IDLResult<Option<DOMString>> {
        self.ReadOptionalText(|rule| rule.ScopeStart())
    }
    fn end(&self) -> IDLResult<Option<DOMString>> {
        self.ReadOptionalText(|rule| rule.ScopeEnd())
    }
}

/// The MediaList of a CSSMediaRule or CSSImportRule (media_list.cc
/// MediaList(CSSRule*)) behind the generated `MediaListImpl`: the rule's
/// MediaQuerySet, read in place; a change replaces the set
/// (Owner()->SetMediaQueries) and the sheet notices the mutation.
pub struct MediaListBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub sheet: StyleSheetRef,
    pub rule: RulePath,
}

impl MediaListBinding<'_, '_> {
    fn Queries(&self) -> Vec<String> {
        RuleOf(self.services, self.sheet, self.rule)
            .and_then(|rule| rule.MediaQueries())
            .unwrap_or_default()
    }
}

impl MediaListImpl for MediaListBinding<'_, '_> {
    // MediaList::mediaText (MediaQuerySet::MediaText); also its stringifier.
    fn mediaText(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Queries().join(", ")))
    }
    // MediaList::setMediaText: the parsed set replaces the rule's.
    #[cfg(cssom_editing)]
    fn setMediaText(&mut self, value: DOMString) -> IDLResult<()> {
        let text = value.ToText();
        let rule = self.rule;
        let _ = MutateSheet(self.services, self.sheet, "", |current| {
            rules::SetMediaText(current, rule.Indices(), &text)
        });
        Ok(())
    }
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Queries().len() as u32)
    }
    // MediaList::item: null past the end.
    fn item(&mut self, index: u32) -> IDLResult<Option<DOMString>> {
        Ok(self
            .Queries()
            .into_iter()
            .nth(index as usize)
            .map(DOMString::Text))
    }
    // MediaList::appendMedium (MediaQuerySet::CopyAndAdd).
    #[cfg(cssom_editing)]
    fn appendMedium(&mut self, medium: DOMString) -> IDLResult<()> {
        let text = medium.ToText();
        let rule = self.rule;
        let _ = MutateSheet(self.services, self.sheet, "", |current| {
            rules::AppendMedium(current, rule.Indices(), &text)
        });
        Ok(())
    }
    // MediaList::deleteMedium: NotFoundError when no query matches.
    #[cfg(cssom_editing)]
    fn deleteMedium(&mut self, medium: DOMString) -> IDLResult<()> {
        let text = medium.ToText();
        let rule = self.rule;
        MutateSheet(self.services, self.sheet, &text, |current| {
            rules::DeleteMedium(current, rule.Indices(), &text)
        })?;
        Ok(())
    }
}

/// The CSSStyleDeclaration of a rule's property set
/// (StyleRuleCSSStyleDeclaration, KeyframeStyleRuleCSSStyleDeclaration;
/// core/css/style_rule_css_style_declaration.cc over
/// abstract_property_set_css_style_declaration.cc) behind the generated
/// `CSSStyleDeclarationImpl`. Reads go to the rule's CSSPropertyValueSet;
/// a write changes the rule's declarations and the sheet notices it
/// (StyleRuleCSSStyleDeclaration::DidMutate -> CSSStyleSheet::DidMutate).
pub struct RuleStyleDeclarationBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub sheet: StyleSheetRef,
    pub rule: RulePath,
}

impl RuleStyleDeclarationBinding<'_, '_> {
    fn Rule(&self) -> Option<CSSOMRule> {
        RuleOf(self.services, self.sheet, self.rule).filter(|rule| rule.Kind().HasStyle())
    }

    fn Value(&self, property: &str) -> String {
        self.Rule().map(|rule| rule.PropertyValue(property)).unwrap_or_default()
    }

    /// AbstractPropertySetCSSStyleDeclaration::SetPropertyInternal.
    fn Write(&self, property: &str, value: &str, priority: &str) -> IDLResult<()> {
        let rule = self.rule;
        MutateSheet(self.services, self.sheet, property, |current| {
            rules::SetProperty(current, rule.Indices(), property, value, priority)
        })?;
        Ok(())
    }
}

impl CSSStyleDeclarationImpl for RuleStyleDeclarationBinding<'_, '_> {
    // PropertySet().AsText().
    fn cssText(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            self.Rule().and_then(|rule| rule.DeclarationsText()).unwrap_or_default(),
        ))
    }
    // AbstractPropertySetCSSStyleDeclaration::setCSSText: the declaration
    // list replaces the rule's declarations.
    fn setCssText(&mut self, value: DOMString) -> IDLResult<()> {
        let text = value.ToText();
        let rule = self.rule;
        MutateSheet(self.services, self.sheet, "", |current| {
            rules::SetDeclarations(current, rule.Indices(), &text)
        })?;
        Ok(())
    }
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Rule().map_or(0, |rule| rule.PropertyNames().len()) as u32)
    }
    fn item(&mut self, index: u32) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            self.Rule()
                .and_then(|rule| rule.PropertyNames().into_iter().nth(index as usize))
                .unwrap_or_default(),
        ))
    }
    fn getPropertyValue(&mut self, property: DOMString) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Value(&property.ToText())))
    }
    fn getPropertyPriority(&mut self, property: DOMString) -> IDLResult<DOMString> {
        let important = self
            .Rule()
            .is_some_and(|rule| rule.PropertyIsImportant(&property.ToText()));
        Ok(DOMString::Text(if important { "important" } else { "" }.into()))
    }
    fn setProperty(
        &mut self,
        property: DOMString,
        value: DOMString,
        priority: DOMString,
    ) -> IDLResult<()> {
        self.Write(&property.ToText(), &value.ToText(), &priority.ToText())
    }
    // AbstractPropertySetCSSStyleDeclaration::removeProperty: the old value.
    fn removeProperty(&mut self, property: DOMString) -> IDLResult<DOMString> {
        let property = property.ToText();
        let rule = self.rule;
        let mut old = String::new();
        MutateSheet(self.services, self.sheet, &property, |current| {
            let (value, mutated) = rules::RemoveProperty(current, rule.Indices(), &property)?;
            old = value;
            Ok(mutated)
        })?;
        Ok(DOMString::Text(old))
    }
    // StyleRuleCSSStyleDeclaration::parentRule: the rule.
    fn parentRule(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(RuleWrapper(self.services, self.sheet, self.rule))
    }
    fn cssFloat(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Value("float")))
    }
    fn setCssFloat(&mut self, value: DOMString) -> IDLResult<()> {
        self.Write("float", &value.ToText(), "")
    }
}

/// V8CSSStyleDeclaration's named / indexed property callbacks on a rule's
/// declaration (CSSStyleDeclaration::AnonymousNamedGetter /
/// AnonymousNamedSetter, css_style_declaration.cc:173-243, over
/// StyleRuleCSSStyleDeclaration), as
/// `css_style_declaration::ResolveNamedPropertyCall` answers them for an
/// element's inline declaration.
pub fn RuleStyleNamedProperty(
    services: &CSSBindingServices<'_>,
    sheet: StyleSheetRef,
    rule: RulePath,
    member: &str,
    arguments: &[HostValue],
    exception: &dyn Fn(&str, &str) -> HostValue,
) -> HostResult {
    let mut declaration = RuleStyleDeclarationBinding {
        services,
        sheet,
        rule,
    };
    let key = match arguments.first() {
        Some(HostValue::String(key)) => Some(key.as_str()),
        _ => None,
    };
    let item_index = if member == "__cssStyleItem" {
        Some(match arguments.first() {
            Some(HostValue::Number(index)) if *index >= 0.0 => *index as usize,
            _ => usize::MAX,
        })
    } else if member == "__cssStyleLength" {
        None
    } else {
        key.and_then(crate::css_style_declaration::CSSStyleArrayIndex)
    };
    if member == "__cssStyleLength" || item_index.is_some() {
        // No indexed setter: an index assignment is ignored.
        if member == NAMED_SETTER {
            return HostResult::default();
        }
        let names = declaration.Rule().map(|rule| rule.PropertyNames()).unwrap_or_default();
        if member == "__cssStyleLength" {
            return host_value(HostValue::Number(names.len() as f64));
        }
        let property = names.into_iter().nth(item_index.unwrap_or(usize::MAX));
        return match (member, property) {
            ("__cssStyleItem", property) => host_value(HostValue::String(property.unwrap_or_default())),
            (NAMED_QUERY, property) => host_value(HostValue::Boolean(property.is_some())),
            (_, Some(property)) => host_value(HostValue::String(property)),
            (_, None) => unhandled(),
        };
    }
    let Some(property) = key.and_then(crate::css_style_declaration::CssPropertyInfo) else {
        return unhandled();
    };
    match member {
        NAMED_QUERY => host_value(HostValue::Boolean(true)),
        NAMED_SETTER => {
            let Some(HostValue::String(value)) = arguments.get(1) else {
                return type_error("style value is required");
            };
            match declaration.Write(&property.name, value, "") {
                Ok(()) => HostResult::default(),
                Err(error) => match error.AsDOM() {
                    Some((name, message)) => HostResult {
                        thrown: Some(exception(name, message)),
                        ..HostResult::default()
                    },
                    None => error.IntoHostResult(),
                },
            }
        }
        _ => {
            let value = CSSStyleDeclarationImpl::getPropertyValue(
                &mut declaration,
                DOMString::Text(property.name.clone()),
            )
            .map(|value| value.ToText())
            .unwrap_or_default();
            host_value(HostValue::String(value))
        }
    }
}
