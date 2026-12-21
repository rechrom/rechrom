//! Blink core/xml/xpath_value.cc: the XPath value (node-set, boolean,
//! number, string) and its conversions.

use std::cell::Cell;

use foundation::number_conversion::double_conversion::ChromiumDoubleConversion;
use foundation::number_conversion::dtoa::{StringToDoubleUtf16, ToStringWithFixedPrecision};

use super::xpath_node_set::NodeSet;
use super::xpath_util::{SimplifyWhiteSpace, StringValue, XPathTree};

/// Value::Type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    kNodeSetValue,
    kBooleanValue,
    kNumberValue,
    kStringValue,
}

/// xpath::Value. A string value's node set and a non-node-set value's are
/// the empty set (ValueData's and the static empty one).
#[derive(Clone, Debug)]
pub enum Value {
    NodeSet(NodeSet),
    Boolean(bool),
    Number(f64),
    String(String),
}

static EMPTY_NODE_SET: NodeSet = NodeSet::new();

impl Value {
    pub fn GetType(&self) -> ValueType {
        match self {
            Self::NodeSet(_) => ValueType::kNodeSetValue,
            Self::Boolean(_) => ValueType::kBooleanValue,
            Self::Number(_) => ValueType::kNumberValue,
            Self::String(_) => ValueType::kStringValue,
        }
    }

    pub fn IsNodeSet(&self) -> bool {
        matches!(self, Self::NodeSet(_))
    }
    pub fn IsBoolean(&self) -> bool {
        matches!(self, Self::Boolean(_))
    }
    pub fn IsNumber(&self) -> bool {
        matches!(self, Self::Number(_))
    }
    pub fn IsString(&self) -> bool {
        matches!(self, Self::String(_))
    }

    // cpp: xpath_value.cc Value::ToNodeSet. During evaluation the context's
    // type conversion error flag records a non-node-set.
    pub fn ToNodeSet(&self, had_type_conversion_error: Option<&Cell<bool>>) -> &NodeSet {
        match self {
            Self::NodeSet(nodes) => nodes,
            _ => {
                if let Some(flag) = had_type_conversion_error {
                    flag.set(true);
                }
                &EMPTY_NODE_SET
            }
        }
    }

    // cpp: xpath_value.cc Value::ModifiableNodeSet: a non-node-set records
    // the conversion error and becomes the empty node-set.
    pub fn ModifiableNodeSet(&mut self, had_type_conversion_error: &Cell<bool>) -> &mut NodeSet {
        if !self.IsNodeSet() {
            had_type_conversion_error.set(true);
            *self = Self::NodeSet(NodeSet::new());
        }
        match self {
            Self::NodeSet(nodes) => nodes,
            _ => unreachable!("the value was made a node-set"),
        }
    }

    // cpp: xpath_value.cc Value::ToBoolean.
    pub fn ToBoolean(&self) -> bool {
        match self {
            Self::NodeSet(nodes) => !nodes.IsEmpty(),
            Self::Boolean(value) => *value,
            Self::Number(number) => *number != 0.0 && !number.is_nan(),
            Self::String(string) => !string.is_empty(),
        }
    }

    // cpp: xpath_value.cc Value::ToNumber.
    pub fn ToNumber(&self, tree: &XPathTree<'_>) -> f64 {
        match self {
            Self::NodeSet(_) => StringToNumber(&self.ToString(tree)),
            Self::Number(number) => *number,
            Self::String(string) => StringToNumber(string),
            Self::Boolean(value) => {
                if *value {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    // cpp: xpath_value.cc Value::ToString.
    pub fn ToString(&self, tree: &XPathTree<'_>) -> String {
        match self {
            Self::NodeSet(nodes) => match nodes.FirstNode(tree) {
                None => String::new(),
                Some(node) => StringValue(tree, node),
            },
            Self::String(string) => string.clone(),
            Self::Number(number) => NumberToString(*number),
            Self::Boolean(value) => (if *value { "true" } else { "false" }).into(),
        }
    }
}

/// The string case of Value::ToNumber: String::toDouble() supports
/// exponential notation, which is not allowed in XPath.
pub fn StringToNumber(string: &str) -> f64 {
    let simplified = SimplifyWhiteSpace(string, foundation::unicode::IsSpaceOrNewline);
    let units: Vec<u16> = simplified.encode_utf16().collect();
    if units
        .iter()
        .any(|&c| !(b'0' as u16..=b'9' as u16).contains(&c) && c != b'.' as u16 && c != b'-' as u16)
    {
        return f64::NAN;
    }
    StringToDoubleUtf16(&units, &ChromiumDoubleConversion).unwrap_or(f64::NAN)
}

/// The number case of Value::ToString: NaN, 0, the infinities, then
/// String::Number(double) (six significant digits, trailing zeros removed).
pub fn NumberToString(number: f64) -> String {
    if number.is_nan() {
        return "NaN".into();
    }
    if number == 0.0 {
        return "0".into();
    }
    if number.is_infinite() {
        return (if number.is_sign_negative() { "-Infinity" } else { "Infinity" }).into();
    }
    ToStringWithFixedPrecision(number, 6, &ChromiumDoubleConversion).unwrap_or_default()
}
