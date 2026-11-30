//! The CSS namespace (Blink core/css/css.idl, dom_window_css.cc):
//! CSS.supports(property, value), moved from the `cssSupports` arm of
//! `DOMJavaScriptBindings::call` in crates/webapi/webapi/src/dom_bindings.rs.
//! CSS.escape and the condition-text form of CSS.supports are the bootstrap
//! script's.

/// DOMWindowCSS::supports(property, value) over the properties the value
/// parsers below cover.
// cpp: webapi/dom_bindings.cc:650-665
pub fn Supports(property: &str, value: &str) -> bool {
    !value.is_empty()
        && match property {
            "color" | "background-color" | "border-color" => {
                value == "currentcolor" || css_parser::color_parser::ParseCSSColor(value).is_some()
            }
            "width" | "height" | "font-size" | "margin-left" | "padding-left" => {
                value == "auto"
                    || css_parser::length_percentage_parser::ParseLengthPercentage(value, 16.0)
                        .is_some()
            }
            "display" => matches!(
                value,
                "none"
                    | "block"
                    | "inline"
                    | "flex"
                    | "grid"
                    | "inline-block"
                    | "contents"
                    | "table"
            ),
            _ => false,
        }
}
