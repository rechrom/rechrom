//! [Reflect] (Blink bind_gen attribute.py reflected attributes, HTML
//! "reflect"): the getters and setters `webidl_codegen` generates as default
//! `<Name>Impl` methods when an area generates with reflection
//! (`GenerateReflectingBindings`). The area implements the three required
//! methods once for its element receiver; the conversions below are Blink's
//! Element accessors.

use std::rc::Rc;

use super::{DOMString, IDLResult};

/// An element receiver's no-namespace content attributes.
pub trait Reflection {
    /// Element::FastGetAttribute(name): the attribute's value, `None` when
    /// absent.
    fn ReflectedAttribute(&self, name: &str) -> Option<Rc<[u16]>>;
    /// Element::setAttribute(name, value) (`Some`) / removeAttribute(name)
    /// (`None`).
    fn SetReflectedAttribute(&self, name: &str, value: Option<DOMString>) -> IDLResult<()>;
    /// Element::GetURLAttribute (element.cc): the value stripped of leading
    /// and trailing HTML whitespace and completed against the document's
    /// base URL; the empty string for a missing attribute, the value itself
    /// when it does not parse.
    fn ReflectedURL(&self, name: &str) -> IDLResult<DOMString>;

    fn ReflectedString(&self, name: &str) -> IDLResult<DOMString> {
        Ok(self
            .ReflectedAttribute(name)
            .map_or_else(DOMString::default, DOMString::Units))
    }
    fn SetReflectedString(&self, name: &str, value: DOMString) -> IDLResult<()> {
        self.SetReflectedAttribute(name, Some(value))
    }
    /// Element::FastHasAttribute.
    fn ReflectedBoolean(&self, name: &str) -> IDLResult<bool> {
        Ok(self.ReflectedAttribute(name).is_some())
    }
    // cpp: core/dom/element.cc Element::SetBooleanAttribute:
    // setAttribute(name, g_empty_atom) when true, removeAttribute(name)
    // when false (nothing for a missing attribute).
    fn SetReflectedBoolean(&self, name: &str, value: bool) -> IDLResult<()> {
        if value {
            return self.SetReflectedAttribute(name, Some(DOMString::default()));
        }
        if self.ReflectedAttribute(name).is_none() {
            return Ok(());
        }
        self.SetReflectedAttribute(name, None)
    }
    // cpp: core/dom/element.cc Element::GetIntegralAttribute: the HTML
    // signed integer, 0 when the attribute is missing or does not parse.
    fn ReflectedLong(&self, name: &str) -> IDLResult<i32> {
        Ok(self
            .ReflectedAttribute(name)
            .and_then(|value| ParseHTMLInteger(&value))
            .unwrap_or(0))
    }
    // Element::SetIntegralAttribute: setAttribute(name, String::Number).
    fn SetReflectedLong(&self, name: &str, value: i32) -> IDLResult<()> {
        self.SetReflectedAttribute(name, Some(DOMString::Text(value.to_string())))
    }
    // Element::GetUnsignedIntegralAttribute: the HTML non-negative integer
    // when it is at most 2147483647, else 0.
    fn ReflectedUnsignedLong(&self, name: &str) -> IDLResult<u32> {
        Ok(self
            .ReflectedAttribute(name)
            .and_then(|value| ParseHTMLNonNegativeInteger(&value))
            .filter(|value| *value <= i32::MAX as u32)
            .unwrap_or(0))
    }
    // Element::SetUnsignedIntegralAttribute: a value above 2147483647 sets
    // the default (0).
    fn SetReflectedUnsignedLong(&self, name: &str, value: u32) -> IDLResult<()> {
        let value = if value > i32::MAX as u32 { 0 } else { value };
        self.SetReflectedAttribute(name, Some(DOMString::Text(value.to_string())))
    }
}

fn IsHTMLSpace(unit: u16) -> bool {
    matches!(unit, 0x09 | 0x0A | 0x0C | 0x0D | 0x20)
}

/// The value with leading and trailing HTML whitespace removed
/// (StripLeadingAndTrailingHTMLSpaces).
pub fn StripHTMLSpaces(value: &[u16]) -> &[u16] {
    let start = value.iter().position(|&u| !IsHTMLSpace(u)).unwrap_or(value.len());
    let end = value.iter().rposition(|&u| !IsHTMLSpace(u)).map_or(start, |i| i + 1);
    &value[start..end]
}

/// Leading HTML whitespace, an optional sign and the digits that follow
/// (html_parser_idioms.cc ParseHTMLIntegerInternal): `None` without a digit
/// or on overflow.
fn ParseSignedDigits(value: &[u16]) -> Option<(bool, i64)> {
    let mut rest = value;
    while let Some((&first, tail)) = rest.split_first() {
        if !IsHTMLSpace(first) {
            break;
        }
        rest = tail;
    }
    let mut negative = false;
    if let Some((&sign, tail)) = rest.split_first() {
        if sign == u16::from(b'-') {
            negative = true;
            rest = tail;
        } else if sign == u16::from(b'+') {
            rest = tail;
        }
    }
    let digits = rest
        .iter()
        .take_while(|&&u| (u16::from(b'0')..=u16::from(b'9')).contains(&u))
        .count();
    if digits == 0 {
        return None;
    }
    let mut number: i64 = 0;
    for &unit in &rest[..digits] {
        number = number.checked_mul(10)?.checked_add(i64::from(unit - u16::from(b'0')))?;
        if number > i64::from(u32::MAX) + 1 {
            return None;
        }
    }
    Some((negative, number))
}

// cpp: core/html/parser/html_parser_idioms.cc ParseHTMLInteger.
pub fn ParseHTMLInteger(value: &[u16]) -> Option<i32> {
    let (negative, number) = ParseSignedDigits(value)?;
    let number = if negative { -number } else { number };
    i32::try_from(number).ok()
}

// cpp: core/html/parser/html_parser_idioms.cc ParseHTMLNonNegativeInteger
// ("-0" parses as 0).
pub fn ParseHTMLNonNegativeInteger(value: &[u16]) -> Option<u32> {
    let (negative, number) = ParseSignedDigits(value)?;
    if negative && number != 0 {
        return None;
    }
    u32::try_from(number).ok()
}
