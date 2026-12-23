//! DOMTokenList (Blink core/dom/dom_token_list.cc; idl/dom_token_list.idl)
//! behind the generated `DOMTokenListImpl`, over an element's attribute
//! (Element.classList: `class`; Element.part: `part`; the HTML elements'
//! relList, sizes, blocking, htmlFor and sandbox). The token set is the attribute's
//! SpaceSplitString, read from the live attribute at each call (Blink
//! keeps `token_set_` in sync through DidUpdateAttributeValue); every
//! update step is one setAttribute mutation (DOMTokenList::setValue), which
//! the facade emits after the document borrow is released.
//!
//! The list is a wrapper object of the Window's store; the facade keeps
//! the element's one list ([SameObject]).

use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

use crate::idl::DOMTokenListImpl;
use crate::operations::DOMOperation;

/// A DOMTokenList: its element (wrapper id) and attribute (dom_token_list.h
/// `element_`, `attribute_name_`).
pub struct DOMTokenListNative {
    pub element: u64,
    pub attribute: &'static str,
}

/// html_parser_idioms.h IsHTMLSpace.
fn IsHTMLSpace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0c' | '\r')
}

/// SpaceSplitString: the unique tokens in order.
fn Tokens(value: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    for token in value.split(IsHTMLSpace).filter(|t| !t.is_empty()) {
        if !tokens.iter().any(|t| t == token) {
            tokens.push(token.to_owned());
        }
    }
    tokens
}

fn SyntaxError() -> IDLException {
    IDLException::DOMException {
        name: "SyntaxError".into(),
        message: "The token provided must not be empty.".into(),
    }
}

/// dom_token_list.cc CheckEmptyToken / CheckTokenWithWhitespace.
fn CheckEmpty(token: &str) -> IDLResult<()> {
    if token.is_empty() {
        return Err(SyntaxError());
    }
    Ok(())
}
fn CheckWhitespace(token: &str) -> IDLResult<()> {
    if token.contains(IsHTMLSpace) {
        return Err(IDLException::DOMException {
            name: "InvalidCharacterError".into(),
            message: format!(
                "The token provided ('{token}') contains HTML space characters, which are not valid in tokens."
            ),
        });
    }
    Ok(())
}
fn CheckToken(token: &str) -> IDLResult<()> {
    CheckEmpty(token)?;
    CheckWhitespace(token)
}

/// The receiver of one generated DOMTokenList member.
pub struct DOMTokenListBinding<'a> {
    document: &'a Document,
    list: &'a DOMTokenListNative,
    /// The setAttribute mutation an update step asked for.
    operation: Option<DOMOperation>,
}

impl DOMTokenListBinding<'_> {
    fn Element(&self) -> IDLResult<usize> {
        self.document
            .FindNodeById(self.list.element)
            .filter(|&index| self.document.Node(index).Type() == DOMNodeType::kElement)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    /// DOMTokenList::value: the attribute's value (null when absent).
    fn Value(&self) -> IDLResult<Option<String>> {
        let index = self.Element()?;
        Ok(self
            .document
            .Node(index)
            .FindAttribute(self.list.attribute)
            .map(|attribute| attribute.value.clone()))
    }
    fn TokenSet(&self) -> IDLResult<Vec<String>> {
        Ok(self.Value()?.as_deref().map(Tokens).unwrap_or_default())
    }
    /// DOMTokenList::setValue: Element::setAttribute.
    fn SetValue(&mut self, value: String) -> IDLResult<()> {
        let index = self.Element()?;
        self.operation = Some(crate::element::AttributeOperation(
            self.document,
            index,
            self.list.element,
            "setAttribute",
            &[
                HostValue::String(self.list.attribute.into()),
                HostValue::String(value),
            ],
        ));
        Ok(())
    }
    /// DOMTokenList::UpdateWithTokenSet: the serialized set.
    fn Update(&mut self, tokens: &[String]) -> IDLResult<()> {
        self.SetValue(tokens.join(" "))
    }
    /// The virtual ValidateTokenValue of the list's Blink class, chosen by
    /// its attribute: RelList over `rel`, BlockingAttribute over
    /// `blocking`, HTMLIFrameElementSandbox over `sandbox`; every other list
    /// (classList, part, HTMLLinkElement.sizes, HTMLOutputElement.htmlFor)
    /// is a plain DOMTokenList (dom_token_list.cc:91-95).
    fn ValidateTokenValue(&self, token: &str) -> IDLResult<bool> {
        match self.list.attribute {
            "rel" => {
                let node = self.document.Node(self.Element()?);
                // rel_list.cc:67-82 RelList::ValidateTokenValue.
                if node.IsHTMLElement("link") && SUPPORTED_TOKENS_LINK.contains(&token) {
                    return Ok(true);
                }
                let anchor_area_or_form = node.IsHTMLElement("a")
                    || node.IsHTMLElement("area")
                    || node.IsHTMLElement("form")
                    || node.IsElement("a", DOMNamespace::kSVG)
                    || node.IsElement("a", DOMNamespace::kMathML);
                Ok(anchor_area_or_form && SUPPORTED_TOKENS_ANCHOR_AND_AREA_AND_FORM.contains(&token))
            }
            // blocking_attribute.cc:17-23, 34-37: keywords::kRender.
            "blocking" => Ok(token == "render"),
            // html_iframe_element_sandbox.cc:41-47, 58-62. The
            // allow-same-site-none-cookies token is gated on
            // AllowSameSiteNoneCookiesInSandbox, which has no default status
            // (runtime_enabled_features.json5), so it is not supported.
            "sandbox" => Ok(SUPPORTED_SANDBOX_TOKENS.contains(&token)),
            _ => Err(IDLException::TypeError("DOMTokenList has no supported tokens.".into())),
        }
    }
}

/// rel_list.cc:27-54 SupportedTokensLink (no "monetization": not
/// implemented, crbug.com/1031476).
const SUPPORTED_TOKENS_LINK: [&str; 16] = [
    "preload",
    "preconnect",
    "dns-prefetch",
    "stylesheet",
    "icon",
    "alternate",
    "prefetch",
    "prerender",
    "next",
    "manifest",
    "apple-touch-icon",
    "apple-touch-icon-precomposed",
    "canonical",
    "modulepreload",
    "allowed-alt-sxg",
    "compression-dictionary",
];

/// rel_list.cc:56-65 SupportedTokensAnchorAndAreaAndForm.
const SUPPORTED_TOKENS_ANCHOR_AND_AREA_AND_FORM: [&str; 3] = ["noreferrer", "noopener", "opener"];

/// html_iframe_element_sandbox.cc:21-34 kSupportedSandboxTokens.
const SUPPORTED_SANDBOX_TOKENS: [&str; 13] = [
    "allow-downloads",
    "allow-forms",
    "allow-modals",
    "allow-orientation-lock",
    "allow-pointer-lock",
    "allow-popups",
    "allow-popups-to-escape-sandbox",
    "allow-presentation",
    "allow-same-origin",
    "allow-scripts",
    "allow-storage-access-by-user-activation",
    "allow-top-navigation",
    "allow-top-navigation-by-user-activation",
];

// cpp: third_party/blink/renderer/core/dom/dom_token_list.cc
impl DOMTokenListImpl for DOMTokenListBinding<'_> {
    fn length(&self) -> IDLResult<u32> {
        Ok(self.TokenSet()?.len() as u32)
    }
    fn item(&mut self, index: u32) -> IDLResult<Option<DOMString>> {
        Ok(self
            .TokenSet()?
            .into_iter()
            .nth(index as usize)
            .map(DOMString::Text))
    }
    fn contains(&mut self, token: DOMString) -> IDLResult<bool> {
        let token = token.ToText();
        Ok(self.TokenSet()?.iter().any(|t| *t == token))
    }
    fn add(&mut self, tokens: Vec<DOMString>) -> IDLResult<()> {
        let tokens: Vec<String> = tokens.into_iter().map(|t| t.ToText()).collect();
        for token in &tokens {
            CheckToken(token)?;
        }
        let mut set = self.TokenSet()?;
        for token in tokens {
            if !set.contains(&token) {
                set.push(token);
            }
        }
        self.Update(&set)
    }
    fn remove(&mut self, tokens: Vec<DOMString>) -> IDLResult<()> {
        let tokens: Vec<String> = tokens.into_iter().map(|t| t.ToText()).collect();
        for token in &tokens {
            CheckToken(token)?;
        }
        // dom_token_list.cc: no update while the attribute is absent.
        if self.Value()?.is_none() {
            return Ok(());
        }
        let mut set = self.TokenSet()?;
        set.retain(|t| !tokens.contains(t));
        self.Update(&set)
    }
    fn toggle(&mut self, token: DOMString, force: Option<bool>) -> IDLResult<bool> {
        let token = token.ToText();
        CheckToken(&token)?;
        let mut set = self.TokenSet()?;
        if set.contains(&token) {
            if force != Some(true) {
                set.retain(|t| *t != token);
                self.Update(&set)?;
                return Ok(false);
            }
            return Ok(true);
        }
        if force != Some(false) {
            set.push(token);
            self.Update(&set)?;
            return Ok(true);
        }
        Ok(false)
    }
    fn replace(&mut self, token: DOMString, new_token: DOMString) -> IDLResult<bool> {
        let (token, new_token) = (token.ToText(), new_token.ToText());
        CheckEmpty(&token)?;
        CheckEmpty(&new_token)?;
        CheckWhitespace(&token)?;
        CheckWhitespace(&new_token)?;
        // infra "set replace": the first of token / newToken becomes
        // newToken, the other instance is removed.
        let mut set = self.TokenSet()?;
        let mut found_old = false;
        let mut found_new = false;
        let mut updated = false;
        let mut i = 0;
        while i < set.len() {
            if found_old {
                if set[i] == new_token {
                    set.remove(i);
                    break;
                }
            } else if found_new {
                if set[i] == token {
                    set.remove(i);
                    updated = true;
                    break;
                }
            } else if set[i] == token {
                found_old = true;
                set[i] = new_token.clone();
                updated = true;
            } else if set[i] == new_token {
                found_new = true;
            }
            i += 1;
        }
        if !updated {
            return Ok(false);
        }
        self.Update(&set)?;
        Ok(true)
    }
    /// dom_token_list.cc:232-235 DOMTokenList::supports: the ASCII-lowercased
    /// token through the list's ValidateTokenValue.
    fn supports(&mut self, token: DOMString) -> IDLResult<bool> {
        let token = token.ToText().to_ascii_lowercase();
        self.ValidateTokenValue(&token)
    }
    fn value(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Value()?.unwrap_or_default()))
    }
    fn setValue(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetValue(value.ToText())
    }
    fn iterationItem(&mut self, index: u32) -> IDLResult<Option<DOMString>> {
        self.item(index)
    }
}

/// Dispatch `member` of DOMTokenList on `list`. `None` when DOMTokenList
/// binds no such member for `operation`; otherwise the result, or the
/// setAttribute mutation for the facade to emit first.
pub fn DispatchDOMTokenList(
    document: &Document,
    list: &DOMTokenListNative,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<DOMOperation> {
    let mut binding = DOMTokenListBinding {
        document,
        list,
        operation: None,
    };
    let result: HostResult =
        crate::idl::DispatchDOMTokenList(&mut binding, operation, member, arguments)?;
    if !result.handled {
        return None;
    }
    let raised = result.exception.is_some() || result.thrown.is_some();
    Some(match binding.operation {
        Some(DOMOperation::Mutate {
            mutation,
            trace,
            catch_dom_exception,
            ..
        }) if !raised => DOMOperation::Mutate {
            mutation,
            result,
            trace,
            catch_dom_exception,
        },
        // A raised member or a setAttribute that failed returns as is.
        Some(DOMOperation::Done(failure)) if !raised => DOMOperation::Done(failure),
        _ => DOMOperation::Done(result),
    })
}
