//! CSSStyleSheet, CSSRuleList and DocumentOrShadowRoot style-sheet members
//! (Blink core/css/css_style_sheet.cc, style_sheet_list.cc,
//! core/dom/tree_scope.cc adoptedStyleSheets), moved from the
//! `stylesheet*` / `adoptedStyleSheet*` / `constructedStylesheet*` arms of
//! `DOMJavaScriptBindings::call` in crates/webapi/webapi/src/dom_bindings.rs.
//! The sheets themselves are the Document's `cssom` owners; Style lifecycle
//! work leaves through `doors::InvalidateStyle` / `doors::EmitStyleSheet`.

use std::cell::RefCell;

use dom::persistent_document::DOMNodeType;
use dom::DOM;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind,
};
use webapi_bindings::host_result::{type_error, value as host_value};

use crate::doors::{EmitStyleSheet, InvalidateStyle};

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
            let rule = &sheet.rules[*rule_index as usize];
            let mut text = rule.selector_text.clone() + " {";
            for declaration in &rule.declarations {
                text.push_str(&declaration.property);
                text.push(':');
                text.push_str(&declaration.value);
                text.push(';');
            }
            text.push('}');
            host_value(HostValue::String(text))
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
