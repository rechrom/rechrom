//! The SVG DOM basic types an SVG element's members return (Blink
//! core/svg: SVGAnimatedString / SVGAnimatedHref, SVGAnimatedLength and
//! SVGLengthTearOff, SVGAnimatedRect and SVGRectTearOff, SVGPointTearOff;
//! idl/svg_animated_string.idl, svg_animated_length.idl,
//! svg_animated_rect.idl, svg_length.idl, svg_rect.idl, svg_point.idl) as
//! wrappers of the Window's store.
//!
//! Blink keeps each animated property on its element (SVGElement's
//! SVGAnimatedPropertyBase members) and its base value in sync with the
//! content attribute; a tear-off's setter commits the new value back to the
//! attribute (SVGPropertyTearOffBase::CommitChange ->
//! SVGAnimatedPropertyBase::BaseValueChanged). Here the DOM owner's
//! attribute is the only state: every read parses the live attribute (as
//! SVGAnimatedProperty::AttributeChanged would have), every base-value
//! write is one setAttribute mutation of the serialized value, which the
//! facade emits after the document borrow is released. The animated
//! property objects are [SameObject] per element and attribute (the
//! facade's `svg_properties` table, Blink's element-owned properties); an
//! animated property keeps its baseVal and animVal tear-offs, so both are
//! the same object on every read.
//!
//! Rechrom has no SMIL animation engine, so an animVal is the base value
//! (SVGAnimatedPropertyCommon::CurrentValue without an animation), read
//! only (ThrowReadOnly).
//!
//! Known gap: SVGLengthTearOff::value / setValue / convertToSpecifiedUnits
//! resolve relative units (percentages, font- and viewport-relative units)
//! of a connected element through SVGLengthContext over the element's
//! computed style and viewport (svg_length_tear_off.cc EnsureResolvable).
//! No door reaches that context from the bindings yet, so a relative length
//! answers the NotSupportedError Chromium raises for a disconnected element.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

use dom::persistent_document::DOMNodeType;
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

use crate::idl::*;
use crate::operations::DOMOperation;
use crate::wrappers::{DOMWrapperStore, NativeOf};

const XLINK_NAMESPACE: &str = "http://www.w3.org/1999/xlink";

/// The interfaces of this module's objects.
pub const SVG_TYPE_INTERFACES: &[&str] = &[
    "SVGAnimatedString",
    "SVGAnimatedLength",
    "SVGAnimatedRect",
    "SVGLength",
    "SVGRect",
    "SVGPoint",
];

/// SVGLength::Initial (svg_length.h) of an SVGAnimatedLength: the value an
/// absent or unparsable attribute takes (svg_length.cc
/// g_initial_lengths_table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SVGLengthInitial {
    /// kUnitlessZero: 0 user units.
    UnitlessZero,
    /// kPercent100: 100% (SVGSVGElement width / height).
    Percent100,
}

/// The animated property an SVG element member returns, by the kind of its
/// SVGAnimatedPropertyBase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SVGAnimatedPropertyKind {
    /// SVGAnimatedString over one plain attribute (SVGElement::className's
    /// `class`, SVGAElement::svgTarget's `target`).
    String,
    /// SVGAnimatedHref (svg_animated_href.cc): `href`, or `xlink:href`
    /// while only that one is specified.
    Href,
    /// SVGAnimatedLength with its initial value.
    Length(SVGLengthInitial),
    /// SVGAnimatedRect (SVGFitToViewBox::viewBox).
    Rect,
}

impl SVGAnimatedPropertyKind {
    /// The interface of the property's wrapper.
    pub fn InterfaceName(self) -> &'static str {
        match self {
            Self::String | Self::Href => "SVGAnimatedString",
            Self::Length(_) => "SVGAnimatedLength",
            Self::Rect => "SVGAnimatedRect",
        }
    }
}

/// SVGAnimatedString / SVGAnimatedHref: the element (wrapper id) and its
/// attribute.
pub struct SVGAnimatedStringNative {
    pub element: u64,
    pub attribute: &'static str,
    pub href: bool,
}

/// SVGAnimatedLength: its base and animated SVGLength tear-offs.
pub struct SVGAnimatedLengthNative {
    pub base: Rc<SVGLengthNative>,
    pub anim: Rc<SVGLengthNative>,
}

/// SVGLengthTearOff bound to an element's animated length (the tear-off's
/// binding_ and property_is_anim_val_).
pub struct SVGLengthNative {
    pub element: u64,
    pub attribute: &'static str,
    pub initial: SVGLengthInitial,
    pub anim_val: bool,
}

/// SVGAnimatedRect: its base and animated SVGRect tear-offs.
pub struct SVGAnimatedRectNative {
    pub base: Rc<SVGRectNative>,
    pub anim: Rc<SVGRectNative>,
}

/// SVGRectTearOff (svg_rect_tear_off.cc:34-90). A detached rect has
/// no animated-property binding and owns its mutable SVGRect.
pub enum SVGRectNative {
    Bound {
        element: u64,
        attribute: &'static str,
        anim_val: bool,
    },
    Detached(Cell<[f32; 4]>),
}

/// SVGSVGElement::createSVGRect (svg_svg_element.cc:462-464).
pub fn CreateDetachedRect(store: &dyn DOMWrapperStore) -> HostObjectRef {
    store.Wrap("SVGRect", Rc::new(SVGRectNative::Detached(Cell::new([0.0; 4]))))
}

/// A detached SVGPointTearOff (SVGPointTearOff::CreateDetached): its own
/// mutable point.
pub struct SVGPointNative {
    pub point: Cell<(f32, f32)>,
}

/// The native of element `element`'s animated property `kind` over
/// `attribute`, created once per element and attribute by the facade.
pub fn CreateAnimatedProperty(
    element: u64,
    attribute: &'static str,
    kind: SVGAnimatedPropertyKind,
) -> Rc<dyn Any> {
    match kind {
        SVGAnimatedPropertyKind::String => Rc::new(SVGAnimatedStringNative {
            element,
            attribute,
            href: false,
        }),
        SVGAnimatedPropertyKind::Href => Rc::new(SVGAnimatedStringNative {
            element,
            attribute,
            href: true,
        }),
        SVGAnimatedPropertyKind::Length(initial) => {
            let tear_off = |anim_val| {
                Rc::new(SVGLengthNative {
                    element,
                    attribute,
                    initial,
                    anim_val,
                })
            };
            Rc::new(SVGAnimatedLengthNative {
                base: tear_off(false),
                anim: tear_off(true),
            })
        }
        SVGAnimatedPropertyKind::Rect => {
            let tear_off = |anim_val| {
                Rc::new(SVGRectNative::Bound {
                    element,
                    attribute,
                    anim_val,
                })
            };
            Rc::new(SVGAnimatedRectNative {
                base: tear_off(false),
                anim: tear_off(true),
            })
        }
    }
}

/// SVGPointTearOff::CreateDetached(point).
pub fn CreateDetachedPoint(store: &dyn DOMWrapperStore, x: f32, y: f32) -> HostObjectRef {
    store.Wrap(
        "SVGPoint",
        Rc::new(SVGPointNative {
            point: Cell::new((x, y)),
        }),
    )
}

// ---- Values ----

/// ExceptionMessages::ReadOnly (exception_messages.cc).
fn ReadOnly() -> IDLException {
    IDLException::DOM("NoModificationAllowedError", "This object is read-only.")
}

/// ThrowUnresolvableRelativeLength (svg_length_tear_off.cc).
fn UnresolvableRelativeLength() -> IDLException {
    IDLException::DOM("NotSupportedError", "Could not resolve relative length.")
}

/// The units CSSParser::ParseSingleValue(kX) accepts in an SVG attribute
/// (kSVGAttributeMode: a unitless number is user units), by their CSS text
/// (CSSPrimitiveValue::UnitTypeToString); "" is user units.
const LENGTH_UNITS: &[&str] = &[
    "", "%", "em", "ex", "px", "cm", "mm", "q", "in", "pt", "pc", "rem", "ch", "ic", "lh",
    "rlh", "cap", "rcap", "rex", "rch", "ric", "vw", "vh", "vi", "vb", "vmin", "vmax", "svw",
    "svh", "svi", "svb", "svmin", "svmax", "lvw", "lvh", "lvi", "lvb", "lvmin", "lvmax", "dvw",
    "dvh", "dvi", "dvb", "dvmin", "dvmax", "cqw", "cqh", "cqi", "cqb", "cqmin", "cqmax",
];

/// An SVGLength's numeric literal (CSSNumericLiteralValue): its number and
/// unit.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LengthValue {
    number: f64,
    unit: &'static str,
}

impl LengthValue {
    fn Initial(initial: SVGLengthInitial) -> Self {
        match initial {
            SVGLengthInitial::UnitlessZero => Self { number: 0.0, unit: "" },
            SVGLengthInitial::Percent100 => Self {
                number: 100.0,
                unit: "%",
            },
        }
    }

    /// SVGLengthTearOff::unitType's ToInterfaceConstant.
    fn UnitType(self) -> u16 {
        match self.unit {
            "" => 1,
            "%" => 2,
            "em" => 3,
            "ex" => 4,
            "px" => 5,
            "cm" => 6,
            "mm" => 7,
            "in" => 8,
            "pt" => 9,
            "pc" => 10,
            _ => 0,
        }
    }

    /// CSSNumericLiteralValue::CustomCSSText.
    fn CSSText(self) -> String {
        format!("{}{}", FormatNumber(self.number), self.unit)
    }
}

/// The CSS unit text of SVGLength unit type `unit_type`
/// (svg_length_tear_off.cc IsValidLengthUnit / ToCSSUnitType); `None` for
/// an unknown or invalid unit type.
fn UnitOfType(unit_type: u16) -> Option<&'static str> {
    Some(match unit_type {
        1 => "",
        2 => "%",
        3 => "em",
        4 => "ex",
        5 => "px",
        6 => "cm",
        7 => "mm",
        8 => "in",
        9 => "pt",
        10 => "pc",
        _ => return None,
    })
}

/// CSSPrimitiveValue::ConversionToCanonicalUnitsScaleFactor of an absolute
/// unit (user units are pixels); `None` for a relative unit
/// (CSSPrimitiveValue::IsRelativeUnit, percentages).
fn AbsoluteScale(unit: &str) -> Option<f64> {
    const CSS_PIXELS_PER_INCH: f64 = 96.0;
    Some(match unit {
        "" | "px" => 1.0,
        "cm" => CSS_PIXELS_PER_INCH / 2.54,
        "mm" => CSS_PIXELS_PER_INCH / 25.4,
        "q" => CSS_PIXELS_PER_INCH / 101.6,
        "in" => CSS_PIXELS_PER_INCH,
        "pt" => CSS_PIXELS_PER_INCH / 72.0,
        "pc" => CSS_PIXELS_PER_INCH / 6.0,
        _ => return None,
    })
}

/// The CSS number token at the start of `text` (css_tokenizer.cc
/// ConsumeNumber): its value and the rest of the text.
fn ConsumeNumber(text: &str) -> Option<(f64, &str)> {
    let bytes = text.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end += 1;
    }
    let integer_start = end;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    let mut digits = end > integer_start;
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end += 1;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        digits = true;
    }
    if !digits {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
            end = exponent;
            while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                end += 1;
            }
        }
    }
    let number = text[..end].parse::<f64>().ok()?;
    Some((number, &text[end..]))
}

/// SVGLength::SetValueAsString: one numeric literal of a supported length
/// unit, a number or a percentage (CSSParser::ParseSingleValue(kX) in
/// kSVGAttributeMode). Math functions (calc()) are not parsed here.
fn ParseLength(text: &str) -> Option<LengthValue> {
    let text = text.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c'));
    let (number, rest) = ConsumeNumber(text)?;
    if !number.is_finite() {
        return None;
    }
    let unit = rest.to_ascii_lowercase();
    let unit = *LENGTH_UNITS.iter().find(|known| **known == unit)?;
    Some(LengthValue { number, unit })
}

/// String::Number / StringBuilder::AppendNumber: at most six significant
/// digits, without trailing zeros (NumberToFixedPrecisionString).
pub(crate) fn FormatNumber(number: f64) -> String {
    if number.is_nan() {
        return "NaN".into();
    }
    if number.is_infinite() {
        return (if number > 0.0 { "Infinity" } else { "-Infinity" }).into();
    }
    if number == 0.0 {
        return "0".into();
    }
    let magnitude = number.abs().log10().floor() as i32;
    if !(-7..21).contains(&magnitude) {
        let text = format!("{number:.5e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let exponent: i32 = exponent.parse().unwrap_or(0);
        return format!("{mantissa}e{}{exponent}", if exponent < 0 { "" } else { "+" });
    }
    let decimals = (5 - magnitude).max(0) as usize;
    let text = format!("{number:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    };
    if text == "-0" {
        "0".into()
    } else {
        text
    }
}

/// svg_parser_utilities.h ParseNumber over `text` at `position`: optional
/// leading spaces, the number, then (unless `last`) spaces and one optional
/// comma delimiter.
fn ParseSVGNumber(text: &str, position: &mut usize, last: bool) -> Option<f32> {
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r');
    let rest = &text[*position..];
    let trimmed = rest.trim_start_matches(is_space);
    let (number, after) = ConsumeNumber(trimmed)?;
    let number = number as f32;
    if !number.is_finite() {
        return None;
    }
    let mut consumed = rest.len() - after.len();
    if !last {
        let after_spaces = after.trim_start_matches(is_space);
        let after_delimiter = after_spaces.strip_prefix(',').unwrap_or(after_spaces);
        let after_delimiter = if after_delimiter.len() != after_spaces.len() {
            after_delimiter.trim_start_matches(is_space)
        } else {
            after_delimiter
        };
        consumed = rest.len() - after_delimiter.len();
    }
    *position += consumed;
    Some(number)
}

/// SVGRect::SetValueAsString: four numbers, nothing after the fourth; an
/// invalid or empty string leaves the rect (0, 0, 0, 0).
fn ParseRect(text: Option<&str>) -> [f32; 4] {
    let Some(text) = text else {
        return [0.0; 4];
    };
    let mut position = 0;
    let mut rect = [0.0_f32; 4];
    for (slot, value) in rect.iter_mut().enumerate() {
        match ParseSVGNumber(text, &mut position, slot == 3) {
            Some(number) => *value = number,
            None => return [0.0; 4],
        }
    }
    if !text[position..]
        .trim_start_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r'))
        .is_empty()
    {
        return [0.0; 4];
    }
    rect
}

/// SVGRect::ValueAsString.
fn SerializeRect(rect: [f32; 4]) -> String {
    rect.iter()
        .map(|value| FormatNumber(f64::from(*value)))
        .collect::<Vec<_>>()
        .join(" ")
}

// ---- Binding ----

/// The receiver of one generated SVG basic type member.
pub struct SVGTypeBinding<'a> {
    document: &'a Document,
    store: &'a dyn DOMWrapperStore,
    receiver: u64,
    /// The setAttribute a base-value write asked for.
    operation: Option<DOMOperation>,
}

impl SVGTypeBinding<'_> {
    /// The live element of an animated property (the tear-off's context
    /// element).
    fn Element(&self, element: u64) -> IDLResult<usize> {
        self.document
            .FindNodeById(element)
            .filter(|&index| self.document.Node(index).Type() == DOMNodeType::kElement)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }

    /// The element's attribute `(namespace, local_name)`, matched exactly.
    fn Attribute(&self, index: usize, namespace: &str, local_name: &str) -> Option<String> {
        self.document
            .Node(index)
            .AttributesWithoutUpdate()
            .iter()
            .find(|attribute| attribute.namespace_uri == namespace && attribute.local_name == local_name)
            .map(|attribute| attribute.value.clone())
    }

    /// Element::setAttribute(name, value), or setAttributeNS for xlink:href
    /// (SVGAnimatedString::setBaseVal's attribute write).
    fn SetAttribute(&mut self, element: u64, xlink: bool, name: &str, value: String) -> IDLResult<()> {
        let index = self.Element(element)?;
        let operation = if xlink {
            crate::element::AttributeOperation(
                self.document,
                index,
                element,
                "setAttributeNS",
                &[
                    HostValue::String(XLINK_NAMESPACE.into()),
                    HostValue::String(format!("xlink:{name}")),
                    HostValue::String(value),
                ],
            )
        } else {
            crate::element::AttributeOperation(
                self.document,
                index,
                element,
                "setAttribute",
                &[HostValue::String(name.into()), HostValue::String(value)],
            )
        };
        self.operation = Some(operation);
        Ok(())
    }

    // SVGAnimatedString / SVGAnimatedHref.

    fn AnimatedString(&self) -> IDLResult<Rc<SVGAnimatedStringNative>> {
        NativeOf(self.store, self.receiver)
    }

    /// SVGAnimatedHref::UseXLink: `href` is not specified but `xlink:href`
    /// is.
    fn UsesXLink(&self, native: &SVGAnimatedStringNative, index: usize) -> bool {
        native.href
            && self.Attribute(index, "", native.attribute).is_none()
            && self.Attribute(index, XLINK_NAMESPACE, native.attribute).is_some()
    }

    /// SVGAnimatedString::baseVal (through SVGAnimatedHref::BackingString):
    /// the attribute's value, empty when absent.
    fn StringValue(&self) -> IDLResult<DOMString> {
        let native = self.AnimatedString()?;
        let index = self.Element(native.element)?;
        let namespace = if self.UsesXLink(&native, index) { XLINK_NAMESPACE } else { "" };
        Ok(DOMString::Text(
            self.Attribute(index, namespace, native.attribute).unwrap_or_default(),
        ))
    }

    // SVGLengthTearOff.

    fn Length(&self) -> IDLResult<Rc<SVGLengthNative>> {
        NativeOf(self.store, self.receiver)
    }

    /// The tear-off's target: the attribute's parsed SVGLength, or the
    /// property's initial value when the attribute is absent or invalid
    /// (SVGAnimatedPropertyCommon::AttributeChanged).
    fn LengthValue(&self, native: &SVGLengthNative) -> IDLResult<LengthValue> {
        let index = self.Element(native.element)?;
        Ok(self
            .Attribute(index, "", native.attribute)
            .as_deref()
            .and_then(ParseLength)
            .unwrap_or_else(|| LengthValue::Initial(native.initial)))
    }

    /// A base-value write of the tear-off (CommitChange): the attribute
    /// takes the new value's CSS text. An animVal throws ThrowReadOnly.
    fn CommitLength(&mut self, native: &SVGLengthNative, value: LengthValue) -> IDLResult<()> {
        self.SetAttribute(native.element, false, native.attribute, value.CSSText())
    }

    fn MutableLength(&self) -> IDLResult<Rc<SVGLengthNative>> {
        let native = self.Length()?;
        if native.anim_val {
            return Err(ReadOnly());
        }
        Ok(native)
    }

    // SVGRectTearOff.

    fn Rect(&self) -> IDLResult<Rc<SVGRectNative>> {
        NativeOf(self.store, self.receiver)
    }

    fn RectValue(&self) -> IDLResult<[f32; 4]> {
        match &*self.Rect()? {
            SVGRectNative::Detached(rect) => Ok(rect.get()),
            SVGRectNative::Bound { element, attribute, .. } => {
                let index = self.Element(*element)?;
                Ok(ParseRect(self.Attribute(index, "", attribute).as_deref()))
            }
        }
    }

    // cpp: svg_rect_tear_off.cc:43-77. Only an animVal is immutable.
    // CommitChange has no attribute to synchronize on a detached rect.
    fn SetRectComponent(&mut self, component: usize, value: f32) -> IDLResult<()> {
        match &*self.Rect()? {
            SVGRectNative::Detached(target) => {
                let mut rect = target.get();
                rect[component] = value;
                target.set(rect);
                Ok(())
            }
            SVGRectNative::Bound { anim_val: true, .. } => Err(ReadOnly()),
            SVGRectNative::Bound { element, attribute, .. } => {
                let mut rect = self.RectValue()?;
                rect[component] = value;
                self.SetAttribute(*element, false, attribute, SerializeRect(rect))
            }
        }
    }

    // SVGPointTearOff.

    fn Point(&self) -> IDLResult<Rc<SVGPointNative>> {
        NativeOf(self.store, self.receiver)
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_animated_string.cc,
// svg_animated_href.cc
impl SVGAnimatedStringImpl for SVGTypeBinding<'_> {
    fn baseVal(&self) -> IDLResult<DOMString> {
        self.StringValue()
    }
    fn setBaseVal(&mut self, value: DOMString) -> IDLResult<()> {
        let native = self.AnimatedString()?;
        let index = self.Element(native.element)?;
        let xlink = self.UsesXLink(&native, index);
        self.SetAttribute(native.element, xlink, native.attribute, value.ToText())
    }
    /// No SMIL animation: the current value is the base value.
    fn animVal(&self) -> IDLResult<DOMString> {
        self.StringValue()
    }
}

// cpp: third_party/blink/renderer/core/svg/properties/svg_animated_property.h
// (baseVal / animVal tear-offs of SVGAnimatedLength)
impl SVGAnimatedLengthImpl for SVGTypeBinding<'_> {
    fn baseVal(&self) -> IDLResult<HostObjectRef> {
        let native: Rc<SVGAnimatedLengthNative> = NativeOf(self.store, self.receiver)?;
        Ok(self.store.Wrap("SVGLength", native.base.clone()))
    }
    fn animVal(&self) -> IDLResult<HostObjectRef> {
        let native: Rc<SVGAnimatedLengthNative> = NativeOf(self.store, self.receiver)?;
        Ok(self.store.Wrap("SVGLength", native.anim.clone()))
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_animated_rect.h
impl SVGAnimatedRectImpl for SVGTypeBinding<'_> {
    fn baseVal(&self) -> IDLResult<HostObjectRef> {
        let native: Rc<SVGAnimatedRectNative> = NativeOf(self.store, self.receiver)?;
        Ok(self.store.Wrap("SVGRect", native.base.clone()))
    }
    fn animVal(&self) -> IDLResult<HostObjectRef> {
        let native: Rc<SVGAnimatedRectNative> = NativeOf(self.store, self.receiver)?;
        Ok(self.store.Wrap("SVGRect", native.anim.clone()))
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_length_tear_off.cc
impl SVGLengthImpl for SVGTypeBinding<'_> {
    fn unitType(&self) -> IDLResult<u16> {
        let native = self.Length()?;
        Ok(self.LengthValue(&native)?.UnitType())
    }
    fn value(&self) -> IDLResult<f32> {
        let native = self.Length()?;
        let length = self.LengthValue(&native)?;
        let scale = AbsoluteScale(length.unit).ok_or_else(UnresolvableRelativeLength)?;
        Ok((length.number * scale) as f32)
    }
    fn setValue(&mut self, value: f32) -> IDLResult<()> {
        let native = self.MutableLength()?;
        let length = self.LengthValue(&native)?;
        let scale = AbsoluteScale(length.unit).ok_or_else(UnresolvableRelativeLength)?;
        // SVGLengthContext::ConvertValueFromUserUnits into the target's unit.
        let number = f64::from(value) / scale;
        self.CommitLength(&native, LengthValue { number, ..length })
    }
    fn valueInSpecifiedUnits(&self) -> IDLResult<f32> {
        let native = self.Length()?;
        Ok(self.LengthValue(&native)?.number as f32)
    }
    fn setValueInSpecifiedUnits(&mut self, value: f32) -> IDLResult<()> {
        let native = self.MutableLength()?;
        let length = self.LengthValue(&native)?;
        self.CommitLength(
            &native,
            LengthValue {
                number: f64::from(value),
                ..length
            },
        )
    }
    fn valueAsString(&self) -> IDLResult<DOMString> {
        let native = self.Length()?;
        Ok(DOMString::Text(self.LengthValue(&native)?.CSSText()))
    }
    fn setValueAsString(&mut self, value: DOMString) -> IDLResult<()> {
        let native = self.MutableLength()?;
        let text = value.ToText();
        let Some(length) = ParseLength(&text) else {
            return Err(IDLException::DOM(
                "SyntaxError",
                format!("The value provided ('{text}') is invalid."),
            ));
        };
        self.CommitLength(&native, length)
    }
    fn newValueSpecifiedUnits(&mut self, unit_type: u16, value: f32) -> IDLResult<()> {
        let native = self.MutableLength()?;
        let Some(unit) = UnitOfType(unit_type) else {
            return Err(IDLException::DOM(
                "NotSupportedError",
                format!("Cannot set value with unknown or invalid units ({unit_type})."),
            ));
        };
        self.CommitLength(
            &native,
            LengthValue {
                number: f64::from(value),
                unit,
            },
        )
    }
    fn convertToSpecifiedUnits(&mut self, unit_type: u16) -> IDLResult<()> {
        let native = self.MutableLength()?;
        let Some(unit) = UnitOfType(unit_type) else {
            return Err(IDLException::DOM(
                "NotSupportedError",
                format!("Cannot convert to unknown or invalid units ({unit_type})."),
            ));
        };
        let length = self.LengthValue(&native)?;
        let (Some(from), Some(to)) = (AbsoluteScale(length.unit), AbsoluteScale(unit)) else {
            return Err(UnresolvableRelativeLength());
        };
        // SVGLength::ConvertToSpecifiedUnits: the float user-unit value,
        // then ConvertValueFromUserUnits into the new unit.
        let user_units = f64::from((length.number * from) as f32);
        self.CommitLength(
            &native,
            LengthValue {
                number: user_units / to,
                unit,
            },
        )
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_rect_tear_off.cc
impl SVGRectImpl for SVGTypeBinding<'_> {
    fn x(&self) -> IDLResult<f32> {
        Ok(self.RectValue()?[0])
    }
    fn setX(&mut self, value: f32) -> IDLResult<()> {
        self.SetRectComponent(0, value)
    }
    fn y(&self) -> IDLResult<f32> {
        Ok(self.RectValue()?[1])
    }
    fn setY(&mut self, value: f32) -> IDLResult<()> {
        self.SetRectComponent(1, value)
    }
    fn width(&self) -> IDLResult<f32> {
        Ok(self.RectValue()?[2])
    }
    fn setWidth(&mut self, value: f32) -> IDLResult<()> {
        self.SetRectComponent(2, value)
    }
    fn height(&self) -> IDLResult<f32> {
        Ok(self.RectValue()?[3])
    }
    fn setHeight(&mut self, value: f32) -> IDLResult<()> {
        self.SetRectComponent(3, value)
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_point_tear_off.cc (a
// detached point: no binding, never immutable)
impl SVGPointImpl for SVGTypeBinding<'_> {
    fn x(&self) -> IDLResult<f32> {
        Ok(self.Point()?.point.get().0)
    }
    fn setX(&mut self, value: f32) -> IDLResult<()> {
        let point = self.Point()?;
        let (_, y) = point.point.get();
        point.point.set((value, y));
        Ok(())
    }
    fn y(&self) -> IDLResult<f32> {
        Ok(self.Point()?.point.get().1)
    }
    fn setY(&mut self, value: f32) -> IDLResult<()> {
        let point = self.Point()?;
        let (x, _) = point.point.get();
        point.point.set((x, value));
        Ok(())
    }
}

/// Dispatch one generated member of SVG basic type `interface` on wrapper
/// `receiver`. `None` when the interface binds no such member; otherwise
/// the result, or the base value's setAttribute mutation for the facade to
/// emit first.
pub fn DispatchSVGType(
    document: &Document,
    store: &dyn DOMWrapperStore,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<DOMOperation> {
    let mut binding = SVGTypeBinding {
        document,
        store,
        receiver,
        operation: None,
    };
    let result: HostResult = match interface {
        "SVGAnimatedString" => {
            crate::idl::DispatchSVGAnimatedString(&mut binding, operation, member, arguments)
        }
        "SVGAnimatedLength" => {
            crate::idl::DispatchSVGAnimatedLength(&mut binding, operation, member, arguments)
        }
        "SVGAnimatedRect" => {
            crate::idl::DispatchSVGAnimatedRect(&mut binding, operation, member, arguments)
        }
        "SVGLength" => crate::idl::DispatchSVGLength(&mut binding, operation, member, arguments),
        "SVGRect" => crate::idl::DispatchSVGRect(&mut binding, operation, member, arguments),
        "SVGPoint" => crate::idl::DispatchSVGPoint(&mut binding, operation, member, arguments),
        _ => None,
    }?;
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
        // A setAttribute that failed returns its failure.
        Some(DOMOperation::Done(failure)) if !raised => DOMOperation::Done(failure),
        _ => DOMOperation::Done(result),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lengths_and_view_boxes() {
        assert_eq!(
            ParseLength(" 10PX "),
            Some(LengthValue {
                number: 10.0,
                unit: "px"
            })
        );
        assert_eq!(ParseLength("50%").map(LengthValue::UnitType), Some(2));
        assert_eq!(ParseLength("1e2").map(|l| l.number), Some(100.0));
        assert_eq!(ParseLength("auto"), None);
        assert_eq!(ParseLength("10 px"), None);
        assert_eq!(ParseRect(Some("0 0, 100 50")), [0.0, 0.0, 100.0, 50.0]);
        assert_eq!(ParseRect(Some("0 0 100")), [0.0; 4]);
        assert_eq!(ParseRect(Some("0 0 100 50 1")), [0.0; 4]);
        assert_eq!(FormatNumber(100.0), "100");
        assert_eq!(FormatNumber(f64::from(0.1_f32)), "0.1");
        assert_eq!(FormatNumber(-2.5), "-2.5");
        assert_eq!(SerializeRect([0.0, 0.0, 24.0, 24.0]), "0 0 24 24");
    }
}
