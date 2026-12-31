// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/html_tag_names.json5
//
// HTMLElementFactory constructs each HTML tag as one Blink class
// (html_tag_names.json5 `interfaceName`). Blink then chooses the
// DefaultEventHandler and activation behaviour by that class's virtual
// overrides. Rechrom's DOM keeps one node type, so interaction names the
// class once here and matches on it, in place of the vtable.

/// The Blink HTML element classes whose DefaultEventHandler or activation
/// behaviour interaction runs. Every other element is `Other`
/// (HTMLElement / Element / Node defaults only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HTMLElementClass {
    /// `a`: HTMLAnchorElement.
    Anchor,
    /// `area`: HTMLAreaElement, an HTMLAnchorElement subclass.
    Area,
    /// `button`: HTMLButtonElement.
    Button,
    /// `input`: HTMLInputElement (behaviour by its InputType).
    Input,
    /// `label`: HTMLLabelElement.
    Label,
    Option,
    /// `select`: HTMLSelectElement (behaviour by its SelectType).
    Select,
    /// `summary`: HTMLSummaryElement.
    Summary,
    /// `textarea`: HTMLTextAreaElement.
    TextArea,
    Other,
}

impl HTMLElementClass {
    /// The class HTMLElementFactory constructs for an HTML-namespace element
    /// with this local name.
    pub fn ForHTMLLocalName(local_name: &str) -> Self {
        match local_name {
            "a" => Self::Anchor,
            "area" => Self::Area,
            "button" => Self::Button,
            "input" => Self::Input,
            "label" => Self::Label,
            "option" => Self::Option,
            "select" => Self::Select,
            "summary" => Self::Summary,
            "textarea" => Self::TextArea,
            _ => Self::Other,
        }
    }

    /// HTMLAnchorElement and its HTMLAreaElement subclass.
    pub fn IsAnchor(self) -> bool {
        matches!(self, Self::Anchor | Self::Area)
    }

    /// The form-associated listed controls whose default actions run through
    /// their InputType / SelectType / button behaviour.
    pub fn IsFormControl(self) -> bool {
        matches!(self, Self::Input | Self::TextArea | Self::Select | Self::Button)
    }
}
