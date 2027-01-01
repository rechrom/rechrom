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

use crate::bindings::CSSBindingServices;
use crate::idl::CSSStyleDeclarationImpl;

use crate::doors::{ReadComputedCustomProperty, ReadGridTracks, ReadUsedMetric, UpdateStyleForNode};

/// CSSComputedStyleDeclaration::pseudo_element_specifier_, as
/// CSSSelectorParser::ParsePseudoElement (css_selector_parser.cc:1014-1121)
/// returns it for getComputedStyle's `pseudoElt`: kPseudoIdNone (the
/// element's own style), kPseudoIdInvalid (StyledElement() is null, every
/// property serializes as "") or a pseudo-element, kept as its lowercase
/// name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ComputedStylePseudo {
    #[default]
    None,
    Invalid,
    Named(&'static str),
}

/// The pseudo-element names getComputedStyle resolves
/// (CSSSelectorParser::ParsePseudoType -> CSSSelector::GetPseudoId of a
/// web-exposed pseudo-element).
const PSEUDO_ELEMENT_NAMES: &[&str] = &[
    "before",
    "after",
    "first-letter",
    "first-line",
    "marker",
    "backdrop",
    "placeholder",
    "selection",
    "file-selector-button",
    "scroll-marker",
    "scroll-marker-group",
    "target-text",
    "search-text",
    "spelling-error",
    "grammar-error",
    "details-content",
    "column",
    "check",
    "picker-icon",
];

/// CSSSelectorParser::ParsePseudoElement (css_selector_parser.cc:1014-1121)
/// for getComputedStyle (CSSComputedStyleDeclaration's constructor, css_
/// computed_style_declaration.cc:114-124): up to two leading colons and one
/// identifier, ASCII case-insensitive. The legacy pseudo-elements (before,
/// after, first-letter, first-line) also match with one or no colon
/// (CSSOMGetComputedStylePseudoElementRequiresColon is experimental, so it
/// is off); otherwise no colon ignores the argument (kPseudoIdNone), one
/// colon is invalid, and two colons must name a web-exposed pseudo-element
/// (::-webkit-* / ::-internal-* fall back to the element's style).
pub fn ParsePseudoElement(text: &str) -> ComputedStylePseudo {
    let colons = text.bytes().take(2).take_while(|byte| *byte == b':').count();
    let rest = &text[colons..];
    // An <ident-token> of ASCII name code points (a non-ASCII name is
    // kPseudoIdInvalid, css_selector_parser.cc:1035-1037).
    let bytes = rest.as_bytes();
    let starts_number = bytes.first().is_some_and(u8::is_ascii_digit)
        || (bytes.first() == Some(&b'-') && bytes.get(1).is_some_and(u8::is_ascii_digit));
    let is_ident = !rest.is_empty()
        && rest != "-"
        && !starts_number
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-' || *byte == b'_');
    if is_ident {
        let name = rest.to_ascii_lowercase();
        if let Some(legacy) = ["before", "after", "first-letter", "first-line"]
            .into_iter()
            .find(|legacy| *legacy == name)
        {
            return ComputedStylePseudo::Named(legacy);
        }
        if colons == 2 && (name.starts_with("-webkit-") || name.starts_with("-internal-")) {
            return ComputedStylePseudo::None;
        }
    }
    if colons != 2 {
        return if colons == 1 {
            ComputedStylePseudo::Invalid
        } else {
            ComputedStylePseudo::None
        };
    }
    if !is_ident {
        return ComputedStylePseudo::Invalid;
    }
    let name = rest.to_ascii_lowercase();
    PSEUDO_ELEMENT_NAMES
        .iter()
        .find(|known| **known == name)
        .map_or(ComputedStylePseudo::Invalid, |known| ComputedStylePseudo::Named(*known))
}

/// CSSComputedStyleDeclaration::StyledElement (css_computed_style_
/// declaration.cc:200-214) at arena index `node`: the element itself
/// without a pseudo specifier, its generated PseudoElement node
/// (Element::GetStyledPseudoElement) otherwise. `None` for an invalid
/// specifier, and (a Rechrom gap) for a pseudo-element that has no
/// generated node: Blink's ComputeComputedStyle then resolves
/// Element::EnsureComputedStyle(pseudo) without a node, which Style's
/// element door does not compute yet.
fn StyledElement(document: &DOM, node: usize, pseudo: ComputedStylePseudo) -> Option<usize> {
    match pseudo {
        ComputedStylePseudo::None => Some(node),
        ComputedStylePseudo::Invalid => None,
        ComputedStylePseudo::Named(name) => {
            document.GetDocument().GeneratedPseudoElementNamed(node, name)
        }
    }
}

/// CSSComputedStyleDeclaration::GetPropertyValue for one CSS property name
/// of the element at arena index `node`. Always `Some`; the option
/// is the facade's CallDOMService "handled" shape.
///
/// css_computed_style_declaration.cc:332-390 GetPropertyCSSValue: update
/// style (and layout when the property IsLayoutDependent), then the
/// property's CSSValueFromComputedStyle over the element's ComputedStyle and
/// its layout object, serialized as cssText. Every property goes through
/// Style's translated per-property dispatch; this binding only gathers the
/// layout object facts the layout-dependent properties read.
// cpp: webapi/dom_bindings.cc (computedStyle)
pub fn GetPropertyValue(
    document_owner: &RefCell<DOM>,
    node: usize,
    pseudo: ComputedStylePseudo,
    property: &str,
    update_style: Option<&mut UpdateStyleForNode>,
    read_metric: Option<&mut ReadUsedMetric>,
    read_grid_tracks: Option<&mut ReadGridTracks>,
    read_custom_property: Option<&mut ReadComputedCustomProperty>,
) -> Option<HostResult> {
    use style::queries::{
        CSSComputedStyleDeclaration, ComputedStyleLayoutObject, ComputedStyleValueOptions,
    };
    let empty = || Some(host_value(HostValue::String(String::new())));
    let mut trace = browser_tracing::span("dom", "DOM.ReadComputedStyle");
    // GetPropertyCSSValue: no StyledElement, no value.
    if pseudo == ComputedStylePseudo::Invalid {
        return empty();
    }
    if let Some(update) = update_style {
        // The handle is read before the door runs: the Page borrows the
        // Document mutably for the style update. The originating element's
        // style recalc creates (or removes) its PseudoElement nodes.
        let handle = document_owner.borrow().GetDocument().NodeHandle(node);
        update(handle);
    }
    // StyledElement after the update: the recalc may have replaced the
    // PseudoElement (css_computed_style_declaration.cc:286-289).
    let Some(node) = StyledElement(&document_owner.borrow(), node, pseudo) else {
        return empty();
    };
    let is_pseudo_element = pseudo != ComputedStylePseudo::None;
    // Custom properties (CustomProperty::CSSValueFromComputedStyleInternal):
    // the element's computed variable, from Style's StyleVariables owner.
    // The name must be a valid custom property name (CssPropertyID).
    if property.starts_with("--") {
        let element = document_owner.borrow().GetDocument().ElementHandle(node);
        let value = match (
            style::CSSOMPropertyID(property) == Some(style_values::CSSPropertyID::kVariable),
            read_custom_property,
            element,
        ) {
            (true, Some(read), Some(element)) => read(element, property).unwrap_or_default(),
            _ => String::new(),
        };
        return Some(host_value(HostValue::String(value)));
    }
    // CSSComputedStyleDeclaration::GetPropertyValue: CssPropertyID of the
    // name, an unknown name or an alias resolved first.
    let Some(id) = style::CSSOMPropertyID(property)
        .filter(|id| *id != style_values::CSSPropertyID::kVariable)
        .map(style::css_property_names::ResolveCSSPropertyID)
    else {
        return empty();
    };
    let facts = CSSComputedStyleDeclaration::LayoutObjectFactsFor(id);
    let layout_dependent = facts.Any();
    trace.set("layout_dependent", layout_dependent as u8 as f64);
    // GetPropertyCSSValue updates style and any required layout before
    // borrowing the current computed style. No document borrow may survive
    // a reentrant measurement callback.
    let mut layout_object = None;
    if layout_dependent {
        let (has_box, border_box) = {
            let document = document_owner.borrow();
            let Some(resolved) = document.GetDocument().ResolvedStyleFor(node) else {
                return empty();
            };
            let style = unsafe { resolved.computed_style_owner.Get().as_ref() };
            // No layout object for display:none/contents, including SVG
            // hidden layout containers. A PseudoElement node exists only
            // while its style generates content; its box follows its display
            // (StyledLayoutObject, css_computed_style_declaration.cc:216-227).
            let has_box = (resolved.generates_box || is_pseudo_element)
                && style.is_none_or(|style| {
                    !matches!(
                        style.Display(),
                        style_values::EDisplay::kNone | style_values::EDisplay::kContents
                    )
                });
            (
                has_box,
                style.is_some_and(|style| {
                    style.BoxSizing() == style_values::EBoxSizing::kBorderBox
                }),
            )
        };
        let element = document_owner.borrow().GetDocument().ElementHandle(node);
        // Element::IsInTopLayer, read before any reentrant measurement.
        let in_top_layer =
            facts.top_layer && document_owner.borrow().GetDocument().IsInTopLayer(node);
        let can_read = read_metric.is_some()
            || (facts.grid_columns || facts.grid_rows) && read_grid_tracks.is_some();
        if let (true, Some(element)) = (has_box && can_read, element) {
            let mut read_metric = read_metric;
            let mut read = |name: &str| read_metric.as_deref_mut()?(element, name);
            let mut object = ComputedStyleLayoutObject::default();
            object.in_top_layer = in_top_layer;
            if facts.border_box {
                // LayoutBox::PhysicalBorderBoxRect; `None` for a non-box.
                object.border_box_size = read("borderBoxWidth")
                    .zip(read("borderBoxHeight"))
                    .map(|(w, h)| [w, h]);
            }
            if facts.transform_reference {
                // CSS boxes use the physical border box. SVG children
                // depend on their used transform-box (computed_style_utils.cc:3370-3379).
                object.transform_reference_size = read("transformReferenceWidth")
                    .zip(read("transformReferenceHeight"))
                    .map(|(w, h)| [w as f32, h as f32]);
            }
            if facts.used_size {
                // ComputedStyleUtils::UsedBoxSize (computed_style_utils.cc:
                // 2360-2391): the border box for border-box sizing, else the
                // content box.
                let (width, height) = if border_box {
                    ("borderBoxWidth", "borderBoxHeight")
                } else {
                    ("contentWidth", "contentHeight")
                };
                object.used_size = read(width).zip(read(height)).map(|(w, h)| [w, h]);
            }
            let mut sides = |names: [&str; 4]| -> Option<[f64; 4]> {
                Some([read(names[0])?, read(names[1])?, read(names[2])?, read(names[3])?])
            };
            if facts.margin {
                object.margin_outsets =
                    sides(["marginTop", "marginRight", "marginBottom", "marginLeft"]);
            }
            if facts.padding {
                object.padding_outsets =
                    sides(["paddingTop", "paddingRight", "paddingBottom", "paddingLeft"]);
            }
            if facts.position_offset {
                // ComputedStyleUtils::ValueForPositionOffset's used insets of
                // a positioned layout object; None keeps the computed value.
                object.position_offsets = ["insetTop", "insetRight", "insetBottom", "insetLeft"]
                    .map(|name| read(name));
            }
            if let (Some(grid), Some(read_axis)) = (object.grid_tracks.first_mut(), read_grid_tracks) {
                use style::queries::GridTrackSizingDirection::{kForColumns, kForRows};
                if facts.grid_columns {
                    grid.columns = read_axis(element, kForColumns);
                }
                if facts.grid_rows {
                    grid.rows = read_axis(element, kForRows);
                }
            }
            layout_object = Some(object);
        }
    }
    let _serialization_trace = browser_tracing::span("dom", "DOM.SerializeComputedStyle");
    let document = document_owner.borrow();
    let Some(resolved) = document.GetDocument().ResolvedStyleFor(node) else {
        return empty();
    };
    let Some(style) = resolved.ComputedStyle() else {
        return empty();
    };
    let value = CSSComputedStyleDeclaration::new(Some(style), ComputedStyleValueOptions::default())
        .GetPropertyValue(id, layout_object.as_ref());
    Some(host_value(HostValue::String(value)))
}


/// CSSComputedStyleDeclaration (core/css/css_computed_style_declaration.cc)
/// behind the generated `CSSStyleDeclarationImpl`: reads run the lifecycle
/// doors through [`GetPropertyValue`]; every writer throws
/// NoModificationAllowedError.
pub struct ComputedStyleDeclarationBinding<'s, 'a> {
    services: &'s CSSBindingServices<'a>,
    element: usize,
    pseudo: ComputedStylePseudo,
}

impl<'s, 'a> ComputedStyleDeclarationBinding<'s, 'a> {
    pub fn new(
        services: &'s CSSBindingServices<'a>,
        element: usize,
        pseudo: ComputedStylePseudo,
    ) -> Self {
        Self {
            services,
            element,
            pseudo,
        }
    }

    fn Value(&self, property: &str) -> String {
        let mut doors = self.services.doors.borrow_mut();
        let doors = &mut *doors;
        match GetPropertyValue(
            self.services.document_owner,
            self.element,
            self.pseudo,
            property,
            doors.update_style.as_deref_mut(),
            doors.read_metric.as_deref_mut(),
            doors.read_grid_tracks.as_deref_mut(),
            doors.read_custom_property.as_deref_mut(),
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
    pseudo: ComputedStylePseudo,
    member: &str,
    arguments: &[HostValue],
    exception: &dyn Fn(&str, &str) -> HostValue,
    update_style: Option<&mut UpdateStyleForNode>,
    read_metric: Option<&mut ReadUsedMetric>,
    read_grid_tracks: Option<&mut ReadGridTracks>,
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
                pseudo,
                &property.name,
                update_style,
                read_metric,
                read_grid_tracks,
                // Named properties never name a custom property.
                None,
            )
            .unwrap_or_else(unhandled)
        }
    }
}
