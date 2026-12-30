//! IDL value conversion of host primitives (Blink bindings/core/v8
//! native_value_traits_impl.h, platform/bindings/v8_binding.h
//! ToInt32 / ToUInt32 / ToRestrictedDouble, Web IDL 3.2 "JavaScript type
//! mapping"). The bootstrap wrapper has already run the ECMAScript ToString /
//! ToNumber step that may call author code; these readers apply the IDL
//! range, nullable and container rules to the resulting primitives.

use std::borrow::Cow;
use std::rc::Rc;

use javascript::javascript_runtime::{
    HostObjectRef, HostValue, JavaScriptFunction, JavaScriptNull, JavaScriptUndefined,
};

use super::{IDLContext, IDLResult, IsNullish};

/// An IDL DOMString / USVString / ByteString value. The facade carries
/// strings as UTF-8 and switches to WTF-16 code units only when a value
/// holds a lone surrogate (`HostValue::String16`); a DOMString keeps the
/// representation it arrived in, so setters can hand the units on
/// (`DOMMutation::utf16_value`).
#[derive(Clone, Debug, PartialEq)]
pub enum DOMString {
    Text(String),
    Units(Rc<[u16]>),
}

impl DOMString {
    /// The UTF-8 text (lone surrogates replaced by U+FFFD).
    pub fn ToText(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Units(units) => String::from_utf16_lossy(units),
        }
    }
    /// The WTF-16 code units when the value is not representable as UTF-8.
    pub fn Units(&self) -> Option<Rc<[u16]>> {
        match self {
            Self::Units(units) => Some(units.clone()),
            Self::Text(_) => None,
        }
    }
    /// Length in UTF-16 code units (Blink String::length()).
    pub fn Length(&self) -> usize {
        match self {
            Self::Text(text) => text.encode_utf16().count(),
            Self::Units(units) => units.len(),
        }
    }
    /// The value as UTF-16 code units.
    pub fn ToUnits(&self) -> Vec<u16> {
        match self {
            Self::Text(text) => text.encode_utf16().collect(),
            Self::Units(units) => units.to_vec(),
        }
    }
    /// The DOMString for `units`: UTF-8 when they are well formed.
    pub fn FromUnits(units: &[u16]) -> Self {
        match String::from_utf16(units) {
            Ok(text) => Self::Text(text),
            Err(_) => Self::Units(units.into()),
        }
    }
}

impl Default for DOMString {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

impl From<String> for DOMString {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&str> for DOMString {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}

/// An IDL record<K, V>: ordered (key, value) pairs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IDLRecord<T>(pub Vec<(DOMString, T)>);

/// Host value -> IDL value (Blink NativeValueTraits<T>::NativeValue).
pub trait FromIDLValue: Sized {
    fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self>;
}

/// IDL value -> host value (Blink ToV8Traits<T>::ToV8).
pub trait IntoIDLValue {
    fn IntoIDLValue(self) -> HostValue;
}

// ---------------------------------------------------------------- numbers

/// ECMAScript ToNumber of a primitive host value. Objects reaching the host
/// were not converted by the bootstrap wrapper: a TypeError.
pub fn ToNumber(value: &HostValue, context: &IDLContext) -> IDLResult<f64> {
    Ok(match value {
        HostValue::Number(n) => *n,
        HostValue::Boolean(b) => f64::from(u8::from(*b)),
        HostValue::Undefined(_) => f64::NAN,
        HostValue::Null(_) => 0.0,
        HostValue::String(text) => StringToNumber(text),
        HostValue::String16(units) => StringToNumber(&String::from_utf16_lossy(units)),
        _ => return Err(context.NotOfType()),
    })
}

fn IsJavaScriptWhitespace(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

/// ECMAScript StringToNumber (ECMA-262 7.1.4.1.1).
pub fn StringToNumber(text: &str) -> f64 {
    let text = text.trim_matches(IsJavaScriptWhitespace);
    if text.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = text.strip_prefix(prefix) {
            if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            return digits
                .chars()
                .fold(0.0, |n, c| n * radix as f64 + c.to_digit(radix).unwrap() as f64);
        }
    }
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    if unsigned == "Infinity" {
        return if text.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    // StrDecimalLiteral: digits, one '.', one exponent. Rust's parser also
    // accepts "inf" / "nan", which JavaScript does not.
    if !unsigned
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
        || !unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.')
    {
        return f64::NAN;
    }
    text.parse().unwrap_or(f64::NAN)
}

/// Web IDL [EnforceRange] / [Clamp] on an integer type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntegerConversion {
    Default,
    EnforceRange,
    Clamp,
}

/// The IDL integer types (Web IDL 3.2.4 ConvertToInt).
pub trait IDLInteger: Sized {
    const BITS: u32;
    const SIGNED: bool;
    const NAME: &'static str;
    fn FromF64(value: f64) -> Self;
}

macro_rules! idl_integer {
    ($($ty:ty, $bits:expr, $signed:expr, $name:expr;)*) => {$(
        impl IDLInteger for $ty {
            const BITS: u32 = $bits;
            const SIGNED: bool = $signed;
            const NAME: &'static str = $name;
            fn FromF64(value: f64) -> Self { value as $ty }
        }
        impl FromIDLValue for $ty {
            fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self> {
                ConvertInteger::<$ty>(value, IntegerConversion::Default, context)
            }
        }
        impl IntoIDLValue for $ty {
            fn IntoIDLValue(self) -> HostValue { HostValue::Number(self as f64) }
        }
    )*};
}

idl_integer! {
    i8, 8, true, "byte";
    u8, 8, false, "octet";
    i16, 16, true, "short";
    u16, 16, false, "unsigned short";
    i32, 32, true, "long";
    u32, 32, false, "unsigned long";
    i64, 64, true, "long long";
    u64, 64, false, "unsigned long long";
}

/// Web IDL ConvertToInt(V, bitLength, signedness) with its extended
/// attributes.
pub fn ConvertInteger<T: IDLInteger>(
    value: &HostValue,
    conversion: IntegerConversion,
    context: &IDLContext,
) -> IDLResult<T> {
    let x = ToNumber(value, context)?;
    Ok(T::FromF64(IntegerFromNumber(
        x,
        T::BITS,
        T::SIGNED,
        conversion,
        T::NAME,
        context,
    )?))
}

/// The numeric half of ConvertToInt, exposed for tests.
pub fn IntegerFromNumber(
    x: f64,
    bits: u32,
    signed: bool,
    conversion: IntegerConversion,
    name: &str,
    context: &IDLContext,
) -> IDLResult<f64> {
    let (lower, upper) = if bits == 64 {
        // Web IDL: 64-bit bounds are the safe-integer range.
        if signed {
            (-(2f64.powi(53) - 1.0), 2f64.powi(53) - 1.0)
        } else {
            (0.0, 2f64.powi(53) - 1.0)
        }
    } else if signed {
        (-(2f64.powi(bits as i32 - 1)), 2f64.powi(bits as i32 - 1) - 1.0)
    } else {
        (0.0, 2f64.powi(bits as i32) - 1.0)
    };
    match conversion {
        IntegerConversion::EnforceRange => {
            if !x.is_finite() {
                return Err(context.TypeError(&format!(
                    "Value is {} and could not be converted to '{name}'.",
                    if x.is_nan() { "not a number" } else { "infinite" }
                )));
            }
            let x = x.trunc();
            if x < lower || x > upper {
                return Err(context.TypeError(&format!(
                    "Value is outside the '{name}' value range."
                )));
            }
            return Ok(x + 0.0);
        }
        IntegerConversion::Clamp if !x.is_nan() => {
            let x = x.clamp(lower, upper);
            // Round half to even.
            let rounded = x.round();
            let rounded = if (x - x.trunc()).abs() == 0.5 && rounded % 2.0 != 0.0 {
                rounded - x.signum()
            } else {
                rounded
            };
            return Ok(rounded + 0.0);
        }
        _ => {}
    }
    if !x.is_finite() || x == 0.0 {
        return Ok(0.0);
    }
    let x = x.trunc();
    let modulus = 2f64.powi(bits as i32);
    let x = x.rem_euclid(modulus);
    Ok(if signed && x >= modulus / 2.0 {
        x - modulus
    } else {
        x
    })
}

impl FromIDLValue for f64 {
    // `double`: restricted (finite).
    fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self> {
        let x = ToNumber(value, context)?;
        if !x.is_finite() {
            return Err(context.TypeError("The provided double value is non-finite."));
        }
        Ok(x)
    }
}

impl FromIDLValue for f32 {
    // `float`: restricted, and representable as a finite float.
    fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self> {
        let x = ToNumber(value, context)?;
        if !x.is_finite() || !(x as f32).is_finite() {
            return Err(context.TypeError("The provided float value is non-finite."));
        }
        Ok(x as f32)
    }
}

/// `unrestricted double`.
pub fn ConvertUnrestrictedDouble(value: &HostValue, context: &IDLContext) -> IDLResult<f64> {
    ToNumber(value, context)
}

/// `unrestricted float`.
pub fn ConvertUnrestrictedFloat(value: &HostValue, context: &IDLContext) -> IDLResult<f32> {
    ToNumber(value, context).map(|x| x as f32)
}

impl IntoIDLValue for f64 {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::Number(self)
    }
}

impl IntoIDLValue for f32 {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::Number(self as f64)
    }
}

// ---------------------------------------------------------------- boolean

// ECMAScript ToBoolean of a primitive is infallible.
fn ToBoolean(value: &HostValue) -> bool {
    match value {
        HostValue::Boolean(b) => *b,
        HostValue::Undefined(_) | HostValue::Null(_) => false,
        HostValue::Number(n) => !(n.is_nan() || *n == 0.0),
        HostValue::String(text) => !text.is_empty(),
        HostValue::String16(units) => !units.is_empty(),
        _ => true,
    }
}

impl FromIDLValue for bool {
    fn FromIDLValue(value: &HostValue, _: &IDLContext) -> IDLResult<Self> {
        Ok(ToBoolean(value))
    }
}

impl IntoIDLValue for bool {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::Boolean(self)
    }
}

// ---------------------------------------------------------------- strings

impl FromIDLValue for DOMString {
    fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self> {
        Ok(match value {
            HostValue::String(text) => DOMString::Text(text.clone()),
            HostValue::String16(units) => DOMString::Units(units.clone()),
            primitive @ (HostValue::Boolean(_)
            | HostValue::Number(_)
            | HostValue::Null(_)
            | HostValue::Undefined(_)) => DOMString::Text(
                crate::idl_conversion::dom_string_argument(Some(primitive))
                    .expect("primitive DOMString conversion"),
            ),
            _ => return Err(context.NotOfType()),
        })
    }
}

/// [LegacyNullToEmptyString] DOMString.
pub fn ConvertLegacyNullToEmptyString(
    value: &HostValue,
    context: &IDLContext,
) -> IDLResult<DOMString> {
    if matches!(value, HostValue::Null(_)) {
        return Ok(DOMString::default());
    }
    DOMString::FromIDLValue(value, context)
}

/// USVString: lone surrogates become U+FFFD.
pub fn ConvertUSVString(value: &HostValue, context: &IDLContext) -> IDLResult<DOMString> {
    Ok(match DOMString::FromIDLValue(value, context)? {
        DOMString::Units(units) => DOMString::Text(String::from_utf16_lossy(&units)),
        text => text,
    })
}

/// ByteString: every code unit must be <= 0xFF.
pub fn ConvertByteString(value: &HostValue, context: &IDLContext) -> IDLResult<DOMString> {
    let string = DOMString::FromIDLValue(value, context)?;
    if string.ToUnits().iter().any(|&unit| unit > 0xFF) {
        return Err(context.TypeError(
            "Value is not a valid ByteString.",
        ));
    }
    Ok(string)
}

impl IntoIDLValue for DOMString {
    fn IntoIDLValue(self) -> HostValue {
        match self {
            DOMString::Text(text) => HostValue::String(text),
            DOMString::Units(units) => HostValue::String16(units),
        }
    }
}

impl IntoIDLValue for String {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::String(self)
    }
}

// ------------------------------------------------------ objects and misc

/// An interface-typed value: the wrapper's host object. The receiving
/// implementation checks the brand against its own owner. A wrapper whose
/// native owner is lent with it (`HostValue::Retained`: a platform object
/// of another host namespace, or one the runtime did not localize) is
/// accepted as its wrapper; an implementation that needs the native owner
/// (AbortSignal, Event) reads the raw argument value instead.
///
/// A node wrapper of another Document's bindings (a same-origin frame's
/// Document, or a previous Document of this Window) is not unwrapped: its id
/// counts in that Document's arena, and reading it here would name the
/// receiver Document's node with the same id. Blink accepts any Node
/// (V8Node::HasInstance) and runs the cross-document algorithm (adoption,
/// import, Range::setStart moving the range); a member that implements it
/// reads the raw argument before this conversion
/// (`dom_bindings::cross_document` in the facade), and every other member
/// throws instead of acting on the wrong node.
impl FromIDLValue for HostObjectRef {
    fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self> {
        match value {
            HostValue::Object(object) => Ok(*object),
            HostValue::Retained(..)
                if crate::native_reference::NamesNodeOfAnotherDocument(value) =>
            {
                Err(context.TypeError(
                    "The node belongs to another document (a same-origin frame's); \
                     this operation does not support nodes of another document yet.",
                ))
            }
            HostValue::Retained(_, inner) => Self::FromIDLValue(inner, context),
            _ => Err(context.NotOfType()),
        }
    }
}

impl IntoIDLValue for HostObjectRef {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::Object(self)
    }
}

/// Callback function / callback interface values.
impl FromIDLValue for JavaScriptFunction {
    fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self> {
        match value {
            HostValue::JavaScriptFunction(function) => Ok(function.clone()),
            _ => Err(context.TypeError(&format!(
                "The callback provided as parameter {} is not a function.",
                context.argument
            ))),
        }
    }
}

impl IntoIDLValue for JavaScriptFunction {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::JavaScriptFunction(self)
    }
}

/// `any`, `object`, unions, promises and buffer sources pass through.
impl FromIDLValue for HostValue {
    fn FromIDLValue(value: &HostValue, _: &IDLContext) -> IDLResult<Self> {
        Ok(value.clone())
    }
}

impl IntoIDLValue for HostValue {
    fn IntoIDLValue(self) -> HostValue {
        self
    }
}

// ------------------------------------------------------------- buffer sources

/// An ArrayBuffer / ArrayBufferView / BufferSource / typed-array value: the
/// bytes the bootstrap's `idlBufferSource` copied out of it (Blink
/// NativeValueTraits<DOMArrayBuffer / [AllowShared] DOMArrayBufferView>;
/// the copy stands in for the shared backing store a V8 handle lends).
pub type IDLBufferSource = std::sync::Arc<[u8]>;

pub fn ConvertBufferSource(value: &HostValue, context: &IDLContext) -> IDLResult<IDLBufferSource> {
    match value {
        HostValue::Bytes(bytes) => Ok(bytes.clone()),
        _ => Err(context.NotOfType()),
    }
}

impl IntoIDLValue for IDLBufferSource {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::Bytes(self)
    }
}

/// A buffer view of a [ViewReference] operation (Crypto.getRandomValues,
/// TextEncoder.encodeInto): the caller's view itself, brand-checked by the
/// bootstrap's `idlBufferView`. The implementation reads its element type
/// and length and writes into it through the runtime
/// (`JavaScriptHostRuntime::TypedArrayInfo` / `WriteTypedArray`), as Blink
/// implementations fill a DOMArrayBufferView's backing store in place.
#[derive(Clone)]
pub struct IDLBufferView(pub HostValue);

impl FromIDLValue for IDLBufferView {
    fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self> {
        match value {
            HostValue::JavaScriptValue(_) => Ok(Self(value.clone())),
            _ => Err(context.NotOfType()),
        }
    }
}

impl IntoIDLValue for IDLBufferView {
    fn IntoIDLValue(self) -> HostValue {
        self.0
    }
}

/// A [PassAsSpan] union of a typed array and a sequence of its element type
/// (WebGL's Float32List / Int32List / Uint32List): the bootstrap's `idlSpan`
/// converts either branch to that typed array's bytes, and the
/// implementation receives the elements (Blink's `base::span<const T>`).
pub fn ConvertSpan<T: crate::typed_array::TypedArrayElement>(
    value: &HostValue,
    context: &IDLContext,
) -> IDLResult<Vec<T>> {
    match value {
        HostValue::Bytes(bytes) => {
            crate::typed_array::TypedArrayValues(bytes).ok_or_else(|| context.NotOfType())
        }
        _ => Err(context.NotOfType()),
    }
}

/// `undefined`.
impl IntoIDLValue for () {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::Undefined(JavaScriptUndefined)
    }
}

// ---------------------------------------------------------------- containers

/// Nullable T: null and undefined are null.
impl<T: FromIDLValue> FromIDLValue for Option<T> {
    fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self> {
        if IsNullish(value) {
            return Ok(None);
        }
        T::FromIDLValue(value, context).map(Some)
    }
}

impl<T: IntoIDLValue> IntoIDLValue for Option<T> {
    fn IntoIDLValue(self) -> HostValue {
        match self {
            Some(value) => value.IntoIDLValue(),
            None => HostValue::Null(JavaScriptNull),
        }
    }
}

/// sequence<T> / FrozenArray<T>: the bootstrap passes an Array.
impl<T: FromIDLValue> FromIDLValue for Vec<T> {
    fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self> {
        match value {
            HostValue::Array(items) => items
                .iter()
                .map(|item| T::FromIDLValue(item, context))
                .collect(),
            _ => Err(context.TypeError(
                "The provided value cannot be converted to a sequence.",
            )),
        }
    }
}

impl<T: IntoIDLValue> IntoIDLValue for Vec<T> {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::Array(self.into_iter().map(IntoIDLValue::IntoIDLValue).collect())
    }
}

/// record<DOMString, T>: the bootstrap passes a Record.
impl<T: FromIDLValue> FromIDLValue for IDLRecord<T> {
    fn FromIDLValue(value: &HostValue, context: &IDLContext) -> IDLResult<Self> {
        match value {
            HostValue::Record(fields) => fields
                .iter()
                .map(|(key, item)| Ok((DOMString::Text(key.clone()), T::FromIDLValue(item, context)?)))
                .collect::<IDLResult<Vec<_>>>()
                .map(IDLRecord),
            _ => Err(context.NotOfType()),
        }
    }
}

impl<T: IntoIDLValue> IntoIDLValue for IDLRecord<T> {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::Record(
            self.0
                .into_iter()
                .map(|(key, item)| (key.ToText(), item.IntoIDLValue()))
                .collect(),
        )
    }
}

/// A pair iterator's item (Web IDL 3.7.9.1 "value pairs to iterate over"):
/// the generated iterator reads it as `[key, value]`.
impl<K: IntoIDLValue, V: IntoIDLValue> IntoIDLValue for (K, V) {
    fn IntoIDLValue(self) -> HostValue {
        HostValue::Array(vec![self.0.IntoIDLValue(), self.1.IntoIDLValue()])
    }
}

/// A structured argument as the generated bootstrap passes it
/// (webidl_codegen `Wire::Structured`): `0, value` for a converted value,
/// `1, count, items...` for a sequence and `2, count, key, value...` for a
/// record, rebuilt as the `HostValue::Array` / `HostValue::Record` the
/// sequence and record conversions read.
pub fn WireStructured(slots: &[HostValue]) -> HostValue {
    DecodeStructured(slots, &mut 0)
}

/// One tagged form of [`WireStructured`] starting at `*at`; `*at` moves past
/// it, so consecutive forms decode one after another.
fn DecodeStructured(slots: &[HostValue], at: &mut usize) -> HostValue {
    #[allow(non_snake_case)]
    fn Decode(slots: &[HostValue], at: &mut usize) -> HostValue {
        let next = |at: &mut usize| {
            let value = slots.get(*at).cloned().unwrap_or_default();
            *at += 1;
            value
        };
        let count = |value: HostValue| match value {
            HostValue::Number(n) if n >= 0.0 => n as usize,
            _ => 0,
        };
        match next(at) {
            HostValue::Number(tag) if tag == 1.0 => {
                let length = count(next(at));
                HostValue::Array((0..length).map(|_| Decode(slots, at)).collect())
            }
            HostValue::Number(tag) if tag == 2.0 => {
                let length = count(next(at));
                HostValue::Record(
                    (0..length)
                        .map(|_| {
                            let key = match next(at) {
                                HostValue::String(key) => key,
                                HostValue::String16(units) => String::from_utf16_lossy(&units),
                                _ => String::new(),
                            };
                            (key, Decode(slots, at))
                        })
                        .collect(),
                )
            }
            HostValue::Number(tag) if tag == 0.0 => next(at),
            _ => HostValue::Undefined(JavaScriptUndefined),
        }
    }
    Decode(slots, at)
}

/// The generated dictionary reader visits members in Web IDL order.
/// Direct arguments already have that order on the wire. Nested values
/// and native callers can supply named records in any order.
pub enum DictionaryInput<'a> {
    Record(&'a HostValue),
    Slots { values: &'a [HostValue], tail: usize },
}

impl<'a> DictionaryInput<'a> {
    pub fn Member(&self, index: usize, name: &str) -> Option<&'a HostValue> {
        match self {
            Self::Record(record) => DictionaryMember(record, name),
            Self::Slots { values, .. } => values
                .get(index)
                .filter(|value| !matches!(value, HostValue::Undefined(_))),
        }
    }

    #[inline(never)]
    pub fn BooleanMember(&self, index: usize, name: &str, default: bool) -> bool {
        self.Member(index, name).map_or(default, ToBoolean)
    }

    /// Missing and undefined are absent. Keep structured tails, nullable
    /// values and conversions with IDL attributes on their own wire paths.
    #[inline(never)]
    pub fn OptionalMember<T: FromIDLValue>(
        &self,
        index: usize,
        name: &str,
        context: &IDLContext,
    ) -> IDLResult<Option<T>> {
        self.Member(index, name)
            .map(|value| T::FromIDLValue(value, context))
            .transpose()
    }

    /// Construct the default only when the member was not supplied.
    #[inline(never)]
    pub fn StringMember(
        &self,
        index: usize,
        name: &str,
        default: &str,
        context: &IDLContext,
    ) -> IDLResult<DOMString> {
        match self.Member(index, name) {
            Some(value) => DOMString::FromIDLValue(value, context),
            None => Ok(DOMString::Text(default.into())),
        }
    }

    /// Plain numeric fields of inherited dictionaries (e.g. MouseEventInit).
    /// Keep the lookup and conversion shared across all derived dictionaries.
    #[inline(never)]
    pub fn NumericMember<T: FromIDLValue + Copy>(
        &self,
        index: usize,
        name: &str,
        default: T,
        context: &IDLContext,
    ) -> IDLResult<T> {
        match self.Member(index, name) {
            Some(value) => T::FromIDLValue(value, context),
            None => Ok(default),
        }
    }

    /// Present structured members append one tagged value after the fixed
    /// slots, in member order. A missing slot consumes nothing, including
    /// between two sequences in TouchEventInit.
    pub fn StructuredMember(&mut self, index: usize, name: &str) -> Option<Cow<'a, HostValue>> {
        match self {
            Self::Record(record) => DictionaryMember(record, name).map(Cow::Borrowed),
            Self::Slots { values, tail } => {
                if !matches!(values.get(index), Some(HostValue::Boolean(true))) {
                    return None;
                }
                let value = DecodeStructured(values, tail);
                (!matches!(value, HostValue::Undefined(_))).then_some(Cow::Owned(value))
            }
        }
    }
}

/// Dictionary member lookup in a Record (the bootstrap's dictionary
/// conversion result); `undefined` and `null` dictionaries have no members.
pub fn DictionaryMember<'a>(value: &'a HostValue, name: &str) -> Option<&'a HostValue> {
    match value {
        HostValue::Record(fields) => fields
            .iter()
            .find(|(key, item)| key == name && !matches!(item, HostValue::Undefined(_)))
            .map(|(_, item)| item),
        _ => None,
    }
}

/// Materialize the dictionary branch of a union that crosses as a HostValue.
pub fn WireDictionary(slots: &[HostValue], names: &[&str]) -> HostValue {
    HostValue::Record(
        names
            .iter()
            .zip(slots)
            .filter(|(_, value)| !matches!(value, HostValue::Undefined(_)))
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    )
}

/// A union with a dictionary member as the generated bootstrap passes it:
/// `[is_dictionary, value, member slots...]`. The dictionary branch becomes
/// its Record; any other branch is its converted value.
pub fn WireUnionDictionary(slots: &[HostValue], names: &[&str]) -> HostValue {
    match slots.first() {
        Some(HostValue::Boolean(true)) => WireDictionary(slots.get(2..).unwrap_or(&[]), names),
        Some(HostValue::Boolean(false)) => slots.get(1).cloned().unwrap_or_default(),
        _ => HostValue::Undefined(JavaScriptUndefined),
    }
}

/// A dictionary value must be undefined, null or an object (Record).
pub fn CheckDictionary(value: &HostValue, context: &IDLContext) -> IDLResult<()> {
    match value {
        HostValue::Record(_) | HostValue::Undefined(_) | HostValue::Null(_) => Ok(()),
        _ => Err(context.TypeError("The provided value is not of type 'object'.")),
    }
}

/// An enumeration value must be one of `values`.
pub fn ConvertEnum<'a>(
    value: &HostValue,
    values: &[&'a str],
    context: &IDLContext,
) -> IDLResult<&'a str> {
    let text = DOMString::FromIDLValue(value, context)?.ToText();
    values
        .iter()
        .find(|candidate| **candidate == text)
        .copied()
        .ok_or_else(|| {
            context.TypeError(&format!(
                "The provided value '{text}' is not a valid enum value of type {}.",
                context.type_name
            ))
        })
}
