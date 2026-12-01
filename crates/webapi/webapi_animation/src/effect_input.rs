//! EffectInput::Convert (Chromium core/animation/effect_input.cc at
//! 6c1d401f): the "process a keyframes argument" procedure of Web
//! Animations over a script value, in both forms (an iterable of keyframe
//! objects, effect_input.cc:385-524 ConvertArrayForm, and a
//! property-indexed keyframe object, 567-779 ConvertObjectForm), with the
//! property mapping of AnimationInputHelpers::KeyframeAttributeToCSSProperty.
//!
//! Author code runs as Blink runs it: the BaseKeyframe /
//! BasePropertyIndexedKeyframe members are read in Web IDL dictionary order
//! (composite, easing, offset), the own enumerable property names are read
//! once and sorted by code unit, each animatable property is read once.
//! Property values parse with the translated CSS parser
//! (`style::ParseCSSDeclarationList`, StringKeyframe::SetCSSPropertyValue);
//! a value that does not parse is dropped (Blink logs a console warning).
//! Timeline-range offsets (strings and TimelineRangeOffset objects) are not
//! supported and throw a TypeError.

use animation::script_animation::{ScriptComposite, ScriptKeyframe, ScriptTimingFunction};
use cssom::CSSDeclaration;
use javascript::javascript_runtime::{HostResult, HostSymbol, HostValue, JavaScriptHostRuntime};
use webapi_bindings::idl::{IDLException, IDLResult, ScriptException};

use crate::timing_input::ParseTimingFunction;

fn Rethrow(result: HostResult) -> IDLResult<HostValue> {
    if result.thrown.is_some() || result.exception.is_some() {
        return Err(IDLException::Script(ScriptException {
            thrown: result.thrown,
            exception: result.exception,
        }));
    }
    Ok(result.value)
}

fn IsNullish(value: &HostValue) -> bool {
    matches!(value, HostValue::Null(_) | HostValue::Undefined(_))
}

/// A JavaScript value as a Rust string (ToString, which may run author
/// code).
fn ToText(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> IDLResult<String> {
    match value {
        HostValue::String(text) => return Ok(text.clone()),
        HostValue::String16(units) => return Ok(String::from_utf16_lossy(units)),
        _ => {}
    }
    match Rethrow(runtime.ToString(value))? {
        HostValue::String(text) => Ok(text),
        HostValue::String16(units) => Ok(String::from_utf16_lossy(&units)),
        other => match runtime.PrimitiveString(&other) {
            Some(units) => Ok(String::from_utf16_lossy(&units)),
            None => Err(IDLException::TypeError("Value cannot be converted to a string.".into())),
        },
    }
}

/// ToNumber of a primitive the runtime returned.
fn NumberOf(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> Option<f64> {
    match value {
        HostValue::Number(number) => Some(*number),
        HostValue::JavaScriptValue(_) => {
            // A string crossing as a script value is a DOMString member of
            // the union (not a number); any other primitive is a number
            // crossing as a script value: read it through its string form.
            if runtime.PrimitiveString(value).is_some() || runtime.IsObject(value) {
                return None;
            }
            match runtime.ToString(value).value {
                HostValue::String(text) => text.trim().parse().ok(),
                HostValue::String16(units) => String::from_utf16_lossy(&units).trim().parse().ok(),
                _ => None,
            }
        }
        _ => None,
    }
}

fn IsObject(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> bool {
    !IsNullish(value) && runtime.IsObject(value)
}

/// GetMethod(value, @@iterator): the iterator method, if any.
fn IteratorMethod(
    runtime: &mut dyn JavaScriptHostRuntime,
    value: &HostValue,
) -> IDLResult<Option<HostValue>> {
    let key = runtime.WellKnownSymbol(HostSymbol::kIterator);
    let method = Rethrow(runtime.GetPropertyWithKey(value, &key))?;
    let method = Primitive(runtime, method);
    if IsNullish(&method) {
        return Ok(None);
    }
    if !runtime.IsCallable(&method) {
        return Err(IDLException::TypeError("The object's @@iterator is not callable.".into()));
    }
    Ok(Some(method))
}

/// A Web IDL sequence from an iterable `value` (3.2.27).
fn Sequence(
    runtime: &mut dyn JavaScriptHostRuntime,
    value: &HostValue,
    method: &HostValue,
) -> IDLResult<Vec<HostValue>> {
    match Rethrow(runtime.IterateSequence(value, method))? {
        HostValue::Array(items) => Ok(items),
        _ => Ok(Vec::new()),
    }
}

fn Get(runtime: &mut dyn JavaScriptHostRuntime, object: &HostValue, name: &str) -> IDLResult<HostValue> {
    let value = Rethrow(runtime.GetProperty(object, name))?;
    Ok(Primitive(runtime, value))
}

/// A property read can answer `undefined` / `null` as a script value; the
/// IDL conversions below test them as the plain host variants (Web IDL
/// dictionary member "is undefined", GetMethod's nullish check).
fn Primitive(runtime: &mut dyn JavaScriptHostRuntime, value: HostValue) -> HostValue {
    if !matches!(value, HostValue::JavaScriptValue(_)) {
        return value;
    }
    if runtime.IsUndefined(&value) {
        HostValue::Undefined(Default::default())
    } else if runtime.IsNull(&value) {
        HostValue::Null(Default::default())
    } else {
        value
    }
}

/// The own enumerable string-keyed property names of `object`, sorted "in
/// ascending order by the Unicode codepoints" (CodeUnitCompareLessThan).
fn SortedPropertyNames(runtime: &mut dyn JavaScriptHostRuntime, object: &HostValue) -> IDLResult<Vec<String>> {
    let names = match Rethrow(runtime.OwnEnumerablePropertyNames(object))? {
        HostValue::Array(names) => names,
        _ => Vec::new(),
    };
    let mut result = Vec::with_capacity(names.len());
    for name in &names {
        result.push(ToText(runtime, name)?);
    }
    result.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
    Ok(result)
}

/// CSSAnimations::IsAnimationAffectingProperty (css_animations.cc): the
/// properties keyframes may not set.
fn IsAnimationAffectingProperty(css_name: &str) -> bool {
    css_name.starts_with("animation")
        || css_name.starts_with("transition")
        || css_name.starts_with("view-transition")
        || css_name.starts_with("container")
        || matches!(
            css_name,
            "contain"
                | "direction"
                | "text-combine-upright"
                | "text-orientation"
                | "timeline-scope"
                | "unicode-bidi"
                | "will-change"
                | "writing-mode"
                | "all"
        )
}

/// AnimationInputHelpers::KeyframeAttributeToCSSProperty
/// (animation_input_helpers.cc): the CSS property an IDL attribute name
/// names (`backgroundColor` -> `background-color`, `cssFloat` -> `float`,
/// custom properties as is), or `None`; with IsAnimatableKeyframeAttribute
/// (effect_input.cc:322-332) the property must also not affect
/// animations.
pub fn KeyframeAttributeToCSSProperty(property: &str) -> Option<String> {
    if property.starts_with("--") && property.len() > 2 {
        return Some(property.to_owned());
    }
    if property.starts_with('-')
        || property.contains('-')
        || property.starts_with(|c: char| c.is_ascii_uppercase())
    {
        return None;
    }
    let css = match property {
        "cssFloat" => "float".to_owned(),
        "cssOffset" => "offset".to_owned(),
        _ => {
            let mut css = String::with_capacity(property.len() + 4);
            for character in property.chars() {
                if character.is_ascii_uppercase() {
                    css.push('-');
                    css.push(character.to_ascii_lowercase());
                } else {
                    css.push(character);
                }
            }
            css
        }
    };
    style::CSSOMPropertyID(&css)?;
    (!IsAnimationAffectingProperty(&css)).then_some(css)
}

/// The IDL attribute name of CSS property `css` (getKeyframes, the inverse
/// of [`KeyframeAttributeToCSSProperty`]).
pub fn CSSPropertyToKeyframeAttribute(css: &str) -> String {
    if css.starts_with("--") {
        return css.to_owned();
    }
    match css {
        "float" => return "cssFloat".into(),
        "offset" => return "cssOffset".into(),
        _ => {}
    }
    let mut name = String::with_capacity(css.len());
    let mut upper = false;
    for character in css.chars() {
        if character == '-' {
            upper = true;
        } else if upper {
            name.push(character.to_ascii_uppercase());
            upper = false;
        } else {
            name.push(character);
        }
    }
    name
}

/// StringKeyframe::SetCSSPropertyValue: the longhand declarations `value`
/// sets for CSS property `css`; empty when it does not parse.
fn ParsePropertyValue(css: &str, value: &str) -> Vec<CSSDeclaration> {
    if value.contains(';') || value.contains('{') || value.contains('}') {
        return Vec::new();
    }
    style::ParseCSSDeclarationList(&format!("{css}: {value}"))
        .into_iter()
        .filter(|declaration| !declaration.important)
        .collect()
}

/// A keyframe offset member (KeyframeOffset? = (double or
/// TimelineRangeOffset or DOMString)?): a number in a document timeline.
fn ParseOffset(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> IDLResult<Option<f64>> {
    if IsNullish(value) {
        return Ok(None);
    }
    match NumberOf(runtime, value) {
        Some(offset) if offset.is_finite() => Ok(Some(offset)),
        Some(_) => Err(IDLException::TypeError(
            "The provided double value is non-finite.".into(),
        )),
        None => Err(IDLException::TypeError(
            "Timeline range offsets are not supported for document timelines.".into(),
        )),
    }
}

/// CompositeOperationOrAuto.
fn ParseComposite(text: &str) -> IDLResult<Option<ScriptComposite>> {
    match text {
        "replace" => Ok(Some(ScriptComposite::Replace)),
        "add" => Ok(Some(ScriptComposite::Add)),
        "accumulate" => Ok(Some(ScriptComposite::Accumulate)),
        "auto" => Ok(None),
        _ => Err(IDLException::TypeError(format!(
            "The provided value '{text}' is not a valid enum value of type CompositeOperationOrAuto."
        ))),
    }
}

/// One processed keyframe of the array form before validation.
struct BaseKeyframe {
    offset: Option<f64>,
    easing: String,
    composite: Option<ScriptComposite>,
    pairs: Vec<(String, String)>,
}

// effect_input.cc:385-524 ConvertArrayForm.
fn ConvertArrayForm(
    runtime: &mut dyn JavaScriptHostRuntime,
    items: Vec<HostValue>,
) -> IDLResult<Vec<ScriptKeyframe>> {
    let mut processed = Vec::with_capacity(items.len());
    for keyframe in items {
        let object = IsObject(runtime, &keyframe);
        if !object && !IsNullish(&keyframe) {
            return Err(IDLException::TypeError(
                "Keyframes must be objects, or null or undefined".into(),
            ));
        }
        // NativeValueTraits<BaseKeyframe>: composite, easing, offset.
        let mut base = BaseKeyframe {
            offset: None,
            easing: "linear".into(),
            composite: None,
            pairs: Vec::new(),
        };
        if object {
            let composite = Get(runtime, &keyframe, "composite")?;
            if !matches!(composite, HostValue::Undefined(_)) {
                base.composite = ParseComposite(&ToText(runtime, &composite)?)?;
            }
            let easing = Get(runtime, &keyframe, "easing")?;
            if !matches!(easing, HostValue::Undefined(_)) {
                base.easing = ToText(runtime, &easing)?;
            }
            let offset = Get(runtime, &keyframe, "offset")?;
            base.offset = ParseOffset(runtime, &offset)?;
            // AddPropertyValuePairsForKeyframe (effect_input.cc:334-383).
            for property in SortedPropertyNames(runtime, &keyframe)? {
                if matches!(property.as_str(), "offset" | "float" | "composite" | "easing") {
                    continue;
                }
                let Some(css) = KeyframeAttributeToCSSProperty(&property) else {
                    continue;
                };
                let value = Get(runtime, &keyframe, &property)?;
                if matches!(value, HostValue::Array(_)) || IsArray(runtime, &value) {
                    continue;
                }
                let text = ToText(runtime, &value)?;
                base.pairs.push((css, text));
            }
        }
        processed.push(base);
    }
    // 6. Loosely sorted offsets.
    let mut previous = f64::NEG_INFINITY;
    for keyframe in &processed {
        if let Some(offset) = keyframe.offset {
            if offset < previous {
                return Err(IDLException::TypeError(
                    "Offsets must be monotonically non-decreasing.".into(),
                ));
            }
            previous = offset;
        }
    }
    // 7. Offsets in [0, 1].
    if processed
        .iter()
        .any(|keyframe| keyframe.offset.is_some_and(|offset| !(0.0..=1.0).contains(&offset)))
    {
        return Err(IDLException::TypeError(
            "Offsets must be null or in the range [0,1].".into(),
        ));
    }
    let mut keyframes = Vec::with_capacity(processed.len());
    for base in processed {
        let mut keyframe = ScriptKeyframe {
            offset: base.offset,
            easing: ScriptTimingFunction::default(),
            composite: base.composite,
            properties: Vec::new(),
            declarations: Vec::new(),
        };
        for (css, value) in base.pairs {
            SetKeyframeValue(&mut keyframe, &css, &value);
        }
        // 8.2
        keyframe.easing = ParseTimingFunction(&base.easing)?;
        keyframes.push(keyframe);
    }
    Ok(keyframes)
}

/// Whether `value` is an Array (an `IsArray` value is skipped by
/// AddPropertyValuePairsForKeyframe: "allow-lists" is false).
fn IsArray(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> bool {
    if !IsObject(runtime, value) {
        return false;
    }
    // Arrays have a numeric `length` and Array.prototype's iterator; a
    // plain keyframe value object has not both.
    matches!(runtime.GetProperty(value, "length").value, HostValue::Number(_))
        && IteratorMethod(runtime, value).is_ok_and(|method| method.is_some())
}

/// SetKeyframeValue (effect_input.cc:287-320).
fn SetKeyframeValue(keyframe: &mut ScriptKeyframe, css: &str, value: &str) {
    let declarations = ParsePropertyValue(css, value);
    if declarations.is_empty() {
        return;
    }
    keyframe
        .declarations
        .retain(|existing| !declarations.iter().any(|new| new.property == existing.property));
    keyframe.declarations.extend(declarations);
    keyframe.properties.retain(|(name, _)| name != css);
    keyframe.properties.push((css.to_owned(), value.trim().to_owned()));
}

/// (DOMString or sequence<DOMString>) / (CompositeOperationOrAuto or
/// sequence<...>) members of BasePropertyIndexedKeyframe: the strings.
fn StringOrSequence(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> IDLResult<Option<Vec<String>>> {
    if matches!(value, HostValue::Undefined(_)) {
        return Ok(None);
    }
    if IsObject(runtime, value) {
        if let Some(method) = IteratorMethod(runtime, value)? {
            let items = Sequence(runtime, value, &method)?;
            let mut result = Vec::with_capacity(items.len());
            for item in &items {
                result.push(ToText(runtime, item)?);
            }
            return Ok(Some(result));
        }
    }
    Ok(Some(vec![ToText(runtime, value)?]))
}

// effect_input.cc:567-779 ConvertObjectForm.
fn ConvertObjectForm(
    runtime: &mut dyn JavaScriptHostRuntime,
    object: &HostValue,
) -> IDLResult<Vec<ScriptKeyframe>> {
    // NativeValueTraits<BasePropertyIndexedKeyframe>: composite, easing,
    // offset.
    let composite = Get(runtime, object, "composite")?;
    let composites = match StringOrSequence(runtime, &composite)? {
        None => Vec::new(),
        Some(values) => values
            .iter()
            .map(|value| ParseComposite(value))
            .collect::<IDLResult<Vec<_>>>()?,
    };
    let easing = Get(runtime, object, "easing")?;
    let easings = StringOrSequence(runtime, &easing)?.unwrap_or_default();
    let offset = Get(runtime, object, "offset")?;
    // ExtractPropertyIndexedKeyframeOffsets (effect_input.cc:251-285).
    let offsets: Vec<Option<f64>> = if IsNullish(&offset) {
        Vec::new()
    } else if IsObject(runtime, &offset) {
        match IteratorMethod(runtime, &offset)? {
            Some(method) => {
                let items = Sequence(runtime, &offset, &method)?;
                let mut result = Vec::with_capacity(items.len());
                for item in &items {
                    result.push(ParseOffset(runtime, item)?);
                }
                result
            }
            None => vec![ParseOffset(runtime, &offset)?],
        }
    } else {
        vec![ParseOffset(runtime, &offset)?]
    };
    // The property-indexed values, merged by computed offset.
    let mut keyframes: Vec<(f64, ScriptKeyframe)> = Vec::new();
    for property in SortedPropertyNames(runtime, object)? {
        if matches!(property.as_str(), "offset" | "float" | "composite" | "easing") {
            continue;
        }
        let Some(css) = KeyframeAttributeToCSSProperty(&property) else {
            continue;
        };
        let value = Get(runtime, object, &property)?;
        let values = StringOrSequence(runtime, &value)?.unwrap_or_default();
        let count = values.len();
        for (index, value) in values.iter().enumerate() {
            let computed_offset = if count == 1 {
                1.0
            } else {
                index as f64 / (count - 1) as f64
            };
            let slot = match keyframes
                .iter()
                .position(|(offset, _)| *offset == computed_offset)
            {
                Some(slot) => slot,
                None => {
                    keyframes.push((
                        computed_offset,
                        ScriptKeyframe {
                            offset: None,
                            easing: ScriptTimingFunction::default(),
                            composite: None,
                            properties: Vec::new(),
                            declarations: Vec::new(),
                        },
                    ));
                    keyframes.len() - 1
                }
            };
            SetKeyframeValue(&mut keyframes[slot].1, &css, value);
        }
    }
    // 5.3 Sort by computed offset.
    keyframes.sort_by(|left, right| left.0.total_cmp(&right.0));
    let mut results = Vec::with_capacity(keyframes.len());
    let mut previous = 0.0;
    for (index, (_, mut keyframe)) in keyframes.into_iter().enumerate() {
        if let Some(offset) = offsets.get(index).copied().flatten() {
            if offset < previous {
                return Err(IDLException::TypeError(
                    "Offsets must be monotonically non-decreasing.".into(),
                ));
            }
            previous = offset;
            if !(0.0..=1.0).contains(&offset) {
                return Err(IDLException::TypeError(
                    "Offsets must be null or in the range [0,1].".into(),
                ));
            }
            keyframe.offset = Some(offset);
        }
        if !easings.is_empty() {
            keyframe.easing = ParseTimingFunction(&easings[index % easings.len()])?;
        }
        if !composites.is_empty() {
            keyframe.composite = composites[index % composites.len()];
        }
        results.push(keyframe);
    }
    // 9. Unused easings must parse.
    for easing in easings.iter().skip(results.len()) {
        ParseTimingFunction(easing)?;
    }
    Ok(results)
}

/// EffectInput::ParseKeyframesArgument (effect_input.cc:798-845): null and
/// undefined are no keyframes; an iterable is the array form, any other
/// object the property-indexed form.
pub fn ParseKeyframesArgument(
    runtime: &mut dyn JavaScriptHostRuntime,
    keyframes: &HostValue,
) -> IDLResult<Vec<ScriptKeyframe>> {
    let _trace = browser_tracing::span("animation", "EffectInput.Convert");
    if IsNullish(keyframes) {
        return Ok(Vec::new());
    }
    match IteratorMethod(runtime, keyframes)? {
        Some(method) => {
            let items = Sequence(runtime, keyframes, &method)?;
            ConvertArrayForm(runtime, items)
        }
        None => ConvertObjectForm(runtime, keyframes),
    }
}
