//! HTMLElement (Blink core/html/html_element.cc) and its
//! HTMLOrSVGOrMathMLElement mixin behind the generated `HTMLElementImpl`
//! (idl/html_element.idl, idl/html_or_svg_or_mathml_element.idl): dir,
//! hidden, the popover API and nonce; the [Reflect] attributes are the
//! generated defaults. focus / blur and the CSSOM View offsets are host
//! members (the Page's focus door and the Layout metric door), the
//! GlobalEventHandlers attributes the generator's EventHandler attributes.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use javascript::javascript_runtime::HostValue;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::bindings::HTMLElementBinding;
use crate::idl::{HTMLElementImpl, ShowPopoverOptions};

impl HTMLElementBinding<'_> {
    /// The popover transition `show` of the receiver, with its invoker
    /// (HTMLElement::ShowPopoverInternal / HidePopoverInternal on the DOM
    /// owner's popover lifecycle, which raises the popover's
    /// DOMExceptions).
    fn PopoverMutation(&self, show: bool, source: u64) -> DOMMutation {
        DOMMutation {
            mutation_type: DOMMutationType::kSetPopoverOpen,
            target_node_id: self.receiver,
            bool_value: show,
            source_node_id: source,
            ..Default::default()
        }
    }
}

fn SourceId(source: &HostValue) -> u64 {
    match source {
        HostValue::Object(object) => object.id,
        _ => 0,
    }
}

impl HTMLElementBinding<'_> {
    /// Element::DefaultTabIndex for an HTML element: 0 for the elements
    /// the HTML spec lists (element.cc:859-867: a, area, button, frame,
    /// iframe, input, object, select, textarea and a summary that is the
    /// summary for its parent details; HTMLFormControlElementWithState,
    /// HTMLAnchorElement, HTMLFrameElementBase, HTMLObjectElement and
    /// HTMLSummaryElement override DefaultTabIndex), -1 otherwise.
    fn DefaultTabIndex(&self) -> i32 {
        let node = self.Node();
        let zero = ["a", "area", "button", "frame", "iframe", "input", "object", "select", "textarea"]
            .iter()
            .any(|name| node.IsHTMLElement(name))
            || (node.IsHTMLElement("summary")
                && node.Parent().is_some_and(|parent| {
                    let details = self.document.Node(parent);
                    details.IsHTMLElement("details")
                        && details
                            .Children()
                            .iter()
                            .find(|&&child| self.document.Node(child).IsHTMLElement("summary"))
                            == Some(&self.index)
                }));
        if zero { 0 } else { -1 }
    }
}

impl HTMLElementImpl for HTMLElementBinding<'_> {
    // cpp: element.cc:855-867 tabIndex (GetIntegralAttribute(tabindex,
    // DefaultTabIndex())) / setTabIndex (SetIntegralAttribute).
    fn tabIndex(&self) -> IDLResult<i32> {
        Ok(self
            .Node()
            .AttributeValueUTF16("tabindex")
            .and_then(|value| webapi_bindings::idl::ParseHTMLInteger(&value))
            .unwrap_or_else(|| self.DefaultTabIndex()))
    }
    fn setTabIndex(&mut self, value: i32) -> IDLResult<()> {
        self.SetAttribute("tabindex", DOMString::Text(value.to_string()))
    }

    // cpp: html_element.cc:3785-3807 ToValidDirValue / dir / setDir.
    fn dir(&self) -> IDLResult<DOMString> {
        let value = self.AttributeText("dir").unwrap_or_default();
        let valid = ["ltr", "rtl", "auto"]
            .into_iter()
            .find(|keyword| keyword.eq_ignore_ascii_case(&value))
            .unwrap_or("");
        Ok(DOMString::Text(valid.into()))
    }
    fn setDir(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("dir", value)
    }

    // cpp: html_element.cc:1204-1215 contentEditable over
    // contentEditableNormalized: a missing or invalid value is "inherit",
    // the empty string "true".
    fn contentEditable(&self) -> IDLResult<DOMString> {
        let keyword = match self.AttributeText("contenteditable") {
            None => "inherit",
            Some(value) if value.is_empty() || value.eq_ignore_ascii_case("true") => "true",
            Some(value) if value.eq_ignore_ascii_case("false") => "false",
            Some(value) if value.eq_ignore_ascii_case("plaintext-only") => "plaintext-only",
            Some(_) => "inherit",
        };
        Ok(DOMString::Text(keyword.into()))
    }
    // cpp: html_element.cc:1217-1235 setContentEditable.
    fn setContentEditable(&mut self, value: DOMString) -> IDLResult<()> {
        let text = value.ToText();
        let lower = text.to_ascii_lowercase();
        match lower.as_str() {
            "true" | "false" | "plaintext-only" => {
                self.SetAttribute("contenteditable", DOMString::Text(lower))
            }
            "inherit" if self.AttributeText("contenteditable").is_none() => Ok(()),
            "inherit" => self.RemoveAttribute("contenteditable"),
            _ => Err(IDLException::DOM(
                "SyntaxError",
                format!(
                    "The value provided ('{text}') is not one of 'true', 'false', 'plaintext-only', or 'inherit'."
                ),
            )),
        }
    }
    // cpp: html_element.cc:3666-3668 isContentEditableForBinding ->
    // IsEditableOrEditingHost (html_element.cc:191-217), the DOM owner's
    // attribute-based query.
    fn isContentEditableForBinding(&self) -> IDLResult<bool> {
        Ok(self.document.IsContentEditableForBinding(self.index))
    }

    // cpp: html_element.cc:1237-1285 hidden / setHidden.
    fn hidden(&self) -> IDLResult<HostValue> {
        Ok(match self.AttributeText("hidden") {
            None => HostValue::Boolean(false),
            Some(value) if value.eq_ignore_ascii_case("until-found") => {
                HostValue::String("until-found".into())
            }
            Some(_) => HostValue::Boolean(true),
        })
    }
    fn setHidden(&mut self, value: HostValue) -> IDLResult<()> {
        let set = match Some(value) {
            None | Some(HostValue::Null(_)) | Some(HostValue::Undefined(_)) => None,
            Some(HostValue::Boolean(value)) => value.then_some(""),
            Some(HostValue::Number(value)) => (value != 0.0 && !value.is_nan()).then_some(""),
            Some(HostValue::String(value)) if value.eq_ignore_ascii_case("until-found") => {
                Some("until-found")
            }
            Some(HostValue::String(value)) if value.is_empty() => None,
            Some(HostValue::String16(value)) if value.is_empty() => None,
            Some(HostValue::String16(value))
                if String::from_utf16_lossy(&value).eq_ignore_ascii_case("until-found") =>
            {
                Some("until-found")
            }
            Some(_) => Some(""),
        };
        match set {
            Some(value) => self.SetAttribute("hidden", DOMString::Text(value.into())),
            None if self.AttributeText("hidden").is_none() => Ok(()),
            None => self.RemoveAttribute("hidden"),
        }
    }

    // [Reflect, ReflectOnly=("auto","hint","manual"), ReflectEmpty="auto",
    // ReflectInvalid="manual"] DOMString? popover (html_element.idl).
    fn popover(&self) -> IDLResult<Option<DOMString>> {
        Ok(self.ReflectEnumerated(
            "popover",
            &["auto", "hint", "manual"],
            None,
            "manual",
            Some("auto"),
        ))
    }
    fn setPopover(&mut self, value: Option<DOMString>) -> IDLResult<()> {
        self.SetReflectNullable("popover", value)
    }

    // cpp: html_element.cc:1893-1925 togglePopover: `force` (a boolean, or
    // the options' force) defaults to the opposite of the current state;
    // an aligned state still runs the readiness check. Returns the
    // resulting popover state.
    fn togglePopover(&mut self, options: Option<HostValue>) -> IDLResult<bool> {
        let open = self.document.PopoverOpen(self.index);
        let (force, source) = match &options {
            Some(HostValue::Boolean(force)) => (*force, 0),
            Some(HostValue::Record(members)) => {
                let member = |name: &str| members.iter().find(|(key, _)| key == name).map(|(_, v)| v);
                let force = match member("force") {
                    Some(HostValue::Boolean(force)) => *force,
                    _ => !open,
                };
                (force, member("source").map_or(0, SourceId))
            }
            _ => (!open, 0),
        };
        self.MutatePopup(self.PopoverMutation(force, source))?;
        Ok(force)
    }
    // cpp: html_element.cc:1927-1935 showPopover.
    fn showPopover(&mut self, options: Option<ShowPopoverOptions>) -> IDLResult<()> {
        let source = options
            .and_then(|options| options.source)
            .map_or(0, |source| source.id);
        self.MutatePopup(self.PopoverMutation(true, source))
    }
    // cpp: html_element.cc:2491-2496 hidePopover.
    fn hidePopover(&mut self) -> IDLResult<()> {
        self.MutatePopup(self.PopoverMutation(false, 0))
    }

    // HTMLOrSVGOrMathMLElement.nonce: the content attribute (Rechrom keeps
    // no separate nonce slot and does not hide the attribute).
    fn nonce(&self) -> IDLResult<DOMString> {
        self.ReflectString("nonce")
    }
    fn setNonce(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("nonce", value)
    }
}
