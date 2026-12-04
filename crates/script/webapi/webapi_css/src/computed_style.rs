//! CSSComputedStyleDeclaration (Blink core/css/css_computed_style_declaration.cc
//! and the longhands' CSSValueFromComputedStyleInternal), the native side of
//! getComputedStyle, moved from the `computedStyle` arm of
//! `DOMJavaScriptBindings::CallDOMService` in
//! crates/script/webapi/webapi/src/dom_bindings/services.rs. The lifecycle update
//! and the used layout metrics cross the Page doors in `crate::doors`; the
//! computed values are read from the element's own ComputedStyle owner.

use std::cell::RefCell;

use dom::DOM;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::host_result::value as host_value;
use webapi_bindings::named_properties::{NAMED_QUERY, NAMED_SETTER};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};
use webapi_bindings::idl_conversion::dom_number_string;

use crate::bindings::CSSBindingServices;
use crate::idl::CSSStyleDeclarationImpl;

use crate::doors::{ReadUsedMetric, UpdateStyleForNode};

/// CSSComputedStyleDeclaration::GetPropertyValue for one CSS property name
/// of the element at arena index `node`. Always `Some`; the option
/// is the facade's CallDOMService "handled" shape.
// cpp: webapi/dom_bindings.cc (computedStyle)
pub fn GetPropertyValue(
    document_owner: &RefCell<DOM>,
    node: usize,
    property: &str,
    update_style: Option<&mut UpdateStyleForNode>,
    read_metric: Option<&mut ReadUsedMetric>,
) -> Option<HostResult> {
    let mut trace = browser_tracing::span("dom", "DOM.ReadComputedStyle");
    let layout_dependent = matches!(property, "width" | "height");
    trace.set("layout_dependent", layout_dependent as u8 as f64);
    if let Some(update) = update_style {
        // The handle is read before the door runs: the Page borrows the
        // Document mutably for the style update.
        let handle = document_owner.borrow().GetDocument().NodeHandle(node);
        update(handle);
    }
    // CSSComputedStyleDeclaration::GetPropertyCSSValue updates style and
    // any required layout before borrowing the current computed style.
    // No document borrow may survive a reentrant measurement callback.
    let metric = if layout_dependent {
        let (has_box, border_box) = {
            let document = document_owner.borrow();
            let Some(resolved) = document.GetDocument().ResolvedStyleFor(node) else {
                return Some(host_value(HostValue::String(String::new())));
            };
            // CSSOM resolved width/height use computed lengths for
            // display:none/contents, including SVG hidden layout containers.
            let has_box = resolved.generates_box
                && unsafe { resolved.computed_style_owner.Get().as_ref() }.is_none_or(|style| {
                    !matches!(
                        style.Display(),
                        style_values::EDisplay::kNone | style_values::EDisplay::kContents
                    )
                });
            (
                has_box,
                unsafe { resolved.computed_style_owner.Get().as_ref() }
                    .is_some_and(|style| style.BoxSizing() == style_values::EBoxSizing::kBorderBox),
            )
        };
        if has_box {
            let name = match (property, border_box) {
                ("width", true) => "borderBoxWidth",
                ("height", true) => "borderBoxHeight",
                ("width", false) => "contentWidth",
                _ => "contentHeight",
            };
            let element = document_owner.borrow().GetDocument().ElementHandle(node);
            read_metric.zip(element).and_then(|(read, element)| read(element, name))
        } else {
            None
        }
    } else {
        None
    };
    let _serialization_trace = browser_tracing::span("dom", "DOM.SerializeComputedStyle");
    let document = document_owner.borrow();
    let resolved = document.GetDocument().ResolvedStyleFor(node);
    let Some(resolved) = resolved else {
        return Some(host_value(HostValue::String(String::new())));
    };
    let Some(s) = resolved.ComputedStyle() else {
        return Some(host_value(HostValue::String(String::new())));
    };
    let number = |n: f64| {
        if n.is_nan() {
            if n.is_sign_negative() {
                "-nan".into()
            } else {
                "nan".into()
            }
        } else if n.is_infinite() {
            if n.is_sign_negative() {
                "-inf".into()
            } else {
                "inf".into()
            }
        } else {
            dom_number_string(n)
        }
    };
    let px = |n: f64| format!("{}px", number(n));
    // Source: core/css/properties/longhands/longhands_custom.cc
    // Color::CSSValueFromComputedStyleInternal. CSSOM exposes the
    // resolved current color, not the authored token (which may be an
    // inherited value, currentColor or a custom-property substitution).
    let serialize_color = |color: foundation::Color| {
        use foundation::ColorSpace;
        if foundation::Color::IsLegacyColorSpace(color.GetColorSpace()) {
            let (red, green, blue) = color.ToSRGB();
            let channel = |value: f32| ((value + 1e-7).clamp(0.0, 1.0) * 255.0).round() as i32;
            let red = channel(red);
            let green = channel(green);
            let blue = channel(blue);
            if color.IsOpaque() {
                format!("rgb({red}, {green}, {blue})")
            } else {
                // CSSOM serializes legacy alpha through its 8-bit value,
                // choosing the shortest exact two- or three-decimal form.
                let alpha = ((color.Alpha() + 1e-7) * 255.0).round().clamp(0.0, 255.0);
                let two = (alpha * 100.0 / 255.0).round() / 100.0;
                let serialized = if (two * 255.0).round() == alpha {
                    two
                } else {
                    (alpha * 1000.0 / 255.0).round() / 1000.0
                };
                format!(
                    "rgba({red}, {green}, {blue}, {})",
                    dom_number_string(serialized as f64)
                )
            }
        } else {
            let name = match color.GetColorSpace() {
                ColorSpace::kSRGB => "srgb",
                ColorSpace::kSRGBLinear => "srgb-linear",
                ColorSpace::kDisplayP3 => "display-p3",
                ColorSpace::kDisplayP3Linear => "display-p3-linear",
                ColorSpace::kA98RGB => "a98-rgb",
                ColorSpace::kProPhotoRGB => "prophoto-rgb",
                ColorSpace::kRec2020 => "rec2020",
                ColorSpace::kRec2100Linear => "rec2100-linear",
                ColorSpace::kXYZD50 => "xyz-d50",
                ColorSpace::kXYZD65 => "xyz-d65",
                ColorSpace::kLab => "lab",
                ColorSpace::kOklab => "oklab",
                ColorSpace::kLch => "lch",
                ColorSpace::kOklch => "oklch",
                ColorSpace::kNone => "srgb",
                _ => unreachable!("legacy colors were handled above"),
            };
            let component = |value: f32, is_none: bool| {
                is_none
                    .then(|| "none".into())
                    .unwrap_or_else(|| dom_number_string(value as f64))
            };
            let values = format!(
                "{} {} {}",
                component(color.Param0(), color.Param0IsNone()),
                component(color.Param1(), color.Param1IsNone()),
                component(color.Param2(), color.Param2IsNone())
            );
            let alpha = if color.IsOpaque() && !color.AlphaIsNone() {
                String::new()
            } else {
                format!(" / {}", component(color.Alpha(), color.AlphaIsNone()))
            };
            if foundation::Color::IsLightnessFirstComponent(color.GetColorSpace()) {
                format!("{name}({values}{alpha})")
            } else {
                format!("color({name} {values}{alpha})")
            }
        }
    };
    let value = match property {
        "display" => if resolved.display_contents {
            "contents"
        } else if !resolved.generates_box {
            "none"
        } else {
            match s.Display() {
                style_values::EDisplay::kInline => "inline",
                style_values::EDisplay::kBlock => "block",
                style_values::EDisplay::kListItem
                | style_values::EDisplay::kInlineListItem
                | style_values::EDisplay::kFlowRootListItem
                | style_values::EDisplay::kInlineFlowRootListItem => "list-item",
                style_values::EDisplay::kInlineBlock => "inline-block",
                style_values::EDisplay::kTable => "table",
                style_values::EDisplay::kInlineTable => "inline-table",
                style_values::EDisplay::kTableRowGroup => "table-row-group",
                style_values::EDisplay::kTableHeaderGroup => "table-header-group",
                style_values::EDisplay::kTableFooterGroup => "table-footer-group",
                style_values::EDisplay::kTableRow => "table-row",
                style_values::EDisplay::kTableColumnGroup => "table-column-group",
                style_values::EDisplay::kTableColumn => "table-column",
                style_values::EDisplay::kTableCell => "table-cell",
                style_values::EDisplay::kTableCaption => "table-caption",
                style_values::EDisplay::kWebkitBox | style_values::EDisplay::kFlex => "flex",
                style_values::EDisplay::kWebkitInlineBox | style_values::EDisplay::kInlineFlex => {
                    "inline-flex"
                }
                style_values::EDisplay::kGrid => "grid",
                style_values::EDisplay::kInlineGrid => "inline-grid",
                style_values::EDisplay::kFlowRoot => "flow-root",
                style_values::EDisplay::kMath => "math",
                style_values::EDisplay::kBlockMath => "block math",
                style_values::EDisplay::kRuby => "ruby",
                style_values::EDisplay::kBlockRuby => "block ruby",
                style_values::EDisplay::kRubyText => "ruby-text",
                style_values::EDisplay::kGridLanes => "grid-lanes",
                style_values::EDisplay::kInlineGridLanes => "inline grid-lanes",
                style_values::EDisplay::kLayoutCustom => "block",
                style_values::EDisplay::kInlineLayoutCustom => "inline",
                style_values::EDisplay::kContents => "contents",
                style_values::EDisplay::kNone => "none",
            }
        }
        .into(),
        "position" => match s.GetPosition() {
            style_values::EPosition::kStatic => "static",
            style_values::EPosition::kRelative => "relative",
            style_values::EPosition::kAbsolute => "absolute",
            style_values::EPosition::kFixed => "fixed",
            style_values::EPosition::kSticky => "sticky",
        }
        .into(),
        "direction" => if s.Direction() == foundation::TextDirection::kRtl {
            "rtl"
        } else {
            "ltr"
        }
        .into(),
        "visibility" => match s.Visibility() {
            style_values::style_constants::EVisibility::kVisible => "visible",
            style_values::style_constants::EVisibility::kHidden => "hidden",
            style_values::style_constants::EVisibility::kCollapse => "collapse",
        }
        .into(),
        "box-sizing" => if s.BoxSizing() == style_values::EBoxSizing::kBorderBox {
            "border-box"
        } else {
            "content-box"
        }
        .into(),
        "opacity" => number(s.Opacity() as f64),
        "color" => serialize_color(s.GetCurrentColor(None)),
        "zoom" => number(s.Zoom() as f64),
        "font-size" => px(s.GetFontDescription().SpecifiedSize() as f64),
        "font-weight" => number(s.GetFontDescription().Weight().ToFloat() as f64),
        "font-style" => if s.GetFontDescription().Style().ToFloat() != 0.0 {
            "italic"
        } else {
            "normal"
        }
        .into(),
        "line-height" => {
            style::css_values::Value::Create(s.LineHeight(), s.EffectiveZoom())
                .CssText()
                .Utf8()
        }
        // CSSComputedStyleDeclaration serializes the resolved inherited
        // alignment.  Hydration libraries use this value when replacing
        // one text node with block line wrappers; returning the empty
        // string makes them freeze the wrappers at their `left` fallback
        // even though Layout used the parent's centered alignment.
        "text-align" => match s.GetTextAlign() {
            style_values::ETextAlign::kStart => "start",
            style_values::ETextAlign::kEnd => "end",
            style_values::ETextAlign::kLeft => "left",
            style_values::ETextAlign::kRight => "right",
            style_values::ETextAlign::kCenter => "center",
            style_values::ETextAlign::kJustify => "justify",
            style_values::ETextAlign::kMatchParent => "match-parent",
            style_values::ETextAlign::kWebkitLeft => "-webkit-left",
            style_values::ETextAlign::kWebkitRight => "-webkit-right",
            style_values::ETextAlign::kWebkitCenter => "-webkit-center",
        }
        .into(),
        "text-align-last" => match s.TextAlignLast() {
            style_values::ETextAlignLast::kAuto => "auto",
            style_values::ETextAlignLast::kStart => "start",
            style_values::ETextAlignLast::kEnd => "end",
            style_values::ETextAlignLast::kLeft => "left",
            style_values::ETextAlignLast::kRight => "right",
            style_values::ETextAlignLast::kCenter => "center",
            style_values::ETextAlignLast::kJustify => "justify",
            style_values::ETextAlignLast::kMatchParent => "match-parent",
        }
        .into(),
        "width" | "height" => metric.map(px).unwrap_or_else(|| {
            // Width/Height::CSSValueFromComputedStyleInternal uses the
            // computed Length when no layout object supplies a used size.
            let length = if property == "width" {
                s.Width()
            } else {
                s.Height()
            };
            style::css_values::Value::Create(length, s.EffectiveZoom())
                .CssText()
                .Utf8()
        }),
        "min-width" | "min-height" | "max-width" | "max-height" => {
            // Source: MinWidth/MinHeight/MaxWidth/MaxHeight::
            // CSSValueFromComputedStyleInternal. Unlike width/height these
            // properties always expose the computed Length; there is no
            // layout-object used-size substitution.
            let length = match property {
                "min-width" => s.MinWidth(),
                "min-height" => s.MinHeight(),
                "max-width" => s.MaxWidth(),
                "max-height" => s.MaxHeight(),
                _ => unreachable!(),
            };
            if length.IsAuto() && !(s.IsFlexOrGridOrCustomItem() && !s.IsEnsuredInDisplayNone()) {
                // ComputedStyleUtils::MinWidthOrMinHeightAuto resolves the
                // ordinary block-item initial value to a used zero. Flex,
                // grid and custom-layout items retain the `auto` keyword.
                "0px".into()
            } else if length.IsNone() {
                "none".into()
            } else {
                style::css_values::Value::Create(length, s.EffectiveZoom())
                    .CssText()
                    .Utf8()
            }
        }
        p if p.starts_with("padding-") || p.starts_with("margin-") || p.starts_with("border-") => {
            let side = p.split_once('-').unwrap().1;
            let side = side.strip_suffix("-width").unwrap_or(side);
            if p.starts_with("border-") {
                let width = match side {
                    "top" => s.BorderTopWidth(),
                    "right" => s.BorderRightWidth(),
                    "bottom" => s.BorderBottomWidth(),
                    "left" => s.BorderLeftWidth(),
                    _ => return Some(host_value(HostValue::String(String::new()))),
                };
                px(width as f64 / s.EffectiveZoom().max(f32::MIN_POSITIVE) as f64)
            } else {
                let length = match (p.starts_with("padding-"), side) {
                    (true, "top") => s.PaddingTop(),
                    (true, "right") => s.PaddingRight(),
                    (true, "bottom") => s.PaddingBottom(),
                    (true, "left") => s.PaddingLeft(),
                    (false, "top") => s.MarginTop(),
                    (false, "right") => s.MarginRight(),
                    (false, "bottom") => s.MarginBottom(),
                    (false, "left") => s.MarginLeft(),
                    _ => return Some(host_value(HostValue::String(String::new()))),
                };
                style::css_values::Value::Create(length, s.EffectiveZoom())
                    .CssText()
                    .Utf8()
            }
        }
        p if p.starts_with("--") => resolved
            .custom_properties
            .get(p)
            .and_then(|v| v.clone())
            .unwrap_or_default(),
        _ => String::new(),
    };
    Some(host_value(HostValue::String(value)))
}

/// CSSComputedStyleDeclaration (core/css/css_computed_style_declaration.cc)
/// behind the generated `CSSStyleDeclarationImpl`: reads run the lifecycle
/// doors through [`GetPropertyValue`]; every writer throws
/// NoModificationAllowedError.
pub struct ComputedStyleDeclarationBinding<'s, 'a> {
    services: &'s CSSBindingServices<'a>,
    element: usize,
}

impl<'s, 'a> ComputedStyleDeclarationBinding<'s, 'a> {
    pub fn new(services: &'s CSSBindingServices<'a>, element: usize) -> Self {
        Self {
            services,
            element,
        }
    }

    fn Value(&self, property: &str) -> String {
        let mut doors = self.services.doors.borrow_mut();
        let doors = &mut *doors;
        match GetPropertyValue(
            self.services.document_owner,
            self.element,
            property,
            doors.update_style.as_deref_mut(),
            doors.read_metric.as_deref_mut(),
        )
        .map(|result| result.value)
        {
            Some(HostValue::String(value)) => value,
            _ => String::new(),
        }
    }
}

// css_computed_style_declaration.cc: the read-only CSSOM errors.
fn ReadOnly(property: &str) -> IDLException {
    IDLException::DOM(
        "NoModificationAllowedError",
        format!("These styles are computed, and therefore the '{property}' property is read-only."),
    )
}

impl CSSStyleDeclarationImpl for ComputedStyleDeclarationBinding<'_, '_> {
    // CSSComputedStyleDeclaration::cssText(): the empty string.
    fn cssText(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(String::new()))
    }
    fn setCssText(&mut self, _value: DOMString) -> IDLResult<()> {
        Err(IDLException::DOM(
            "NoModificationAllowedError",
            "These styles are computed, and therefore read-only.",
        ))
    }
    // CSSComputedStyleDeclaration::length() / item() enumerate the
    // computable properties; that table is not projected here yet, so the
    // declaration enumerates as empty (item() past the end is "").
    fn length(&self) -> IDLResult<u32> {
        Ok(0)
    }
    fn item(&mut self, _index: u32) -> IDLResult<DOMString> {
        Ok(DOMString::Text(String::new()))
    }
    fn getPropertyValue(&mut self, property: DOMString) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Value(&property.ToText())))
    }
    // CSSComputedStyleDeclaration::getPropertyPriority(): always "".
    fn getPropertyPriority(&mut self, _property: DOMString) -> IDLResult<DOMString> {
        Ok(DOMString::Text(String::new()))
    }
    fn setProperty(
        &mut self,
        property: DOMString,
        _value: DOMString,
        _priority: DOMString,
    ) -> IDLResult<()> {
        Err(ReadOnly(&property.ToText()))
    }
    fn removeProperty(&mut self, property: DOMString) -> IDLResult<DOMString> {
        Err(ReadOnly(&property.ToText()))
    }
    fn parentRule(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(None)
    }
    fn cssFloat(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Value("float")))
    }
    fn setCssFloat(&mut self, _value: DOMString) -> IDLResult<()> {
        Err(ReadOnly("float"))
    }
}

/// CSSComputedStyleDeclaration's named property callbacks
/// (V8CSSStyleDeclaration's interceptor on a computed declaration of
/// the element at arena index `element`): reads are
/// getPropertyValue of the resolved property, writes of a supported
/// property throw NoModificationAllowedError
/// (css_computed_style_declaration.cc SetPropertyInternal).
#[allow(clippy::too_many_arguments)]
pub fn ComputedStyleNamedProperty(
    document_owner: &RefCell<DOM>,
    element: Option<usize>,
    member: &str,
    arguments: &[HostValue],
    exception: &dyn Fn(&str, &str) -> HostValue,
    update_style: Option<&mut UpdateStyleForNode>,
    read_metric: Option<&mut ReadUsedMetric>,
) -> HostResult {
    let unhandled = webapi_bindings::host_result::unhandled;
    let key = match arguments.first() {
        Some(HostValue::String(key)) => key.as_str(),
        _ => return unhandled(),
    };
    if crate::css_style_declaration::CSSStyleArrayIndex(key).is_some() {
        return unhandled();
    }
    let Some(property) = crate::css_style_declaration::CssPropertyInfo(key) else {
        return unhandled();
    };
    match member {
        NAMED_QUERY => host_value(HostValue::Boolean(true)),
        NAMED_SETTER => HostResult {
            thrown: Some(exception(
                "NoModificationAllowedError",
                &format!(
                    "Failed to set the '{key}' property on 'CSSStyleDeclaration': These styles are computed, and therefore the '{}' property is read-only.",
                    property.name
                ),
            )),
            ..HostResult::default()
        },
        _ => {
            let Some(element) = element else {
                return webapi_bindings::host_result::type_error("host object no longer exists");
            };
            GetPropertyValue(
                document_owner,
                element,
                &property.name,
                update_style,
                read_metric,
            )
            .unwrap_or_else(unhandled)
        }
    }
}
