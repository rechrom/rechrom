//! HTMLCanvasElement script members (Blink core/html/canvas/html_canvas_element.cc,
//! html_canvas_element.idl): width/height reflection and getContext()
//! argument conversion. Moved from crates/webapi/webapi/src/dom_bindings.rs;
//! the facade keeps the `__canvasDimension` / `__canvasSetDimension` /
//! `getContext` dispatch and emits the attribute mutation.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use javascript::javascript_runtime::{HostObjectId, HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::{type_error, value};

/// HTML's non-negative-integer parser used by canvas width/height reflection.
pub fn ParseCanvasDimension(input: &str) -> Option<u32> {
    canvas::ParseCanvasDimension(input)
}

/// The dimension named by the first argument and its element default
/// (300x150).
pub fn CanvasDimension(arguments: &[HostValue]) -> Result<(&str, u32), HostResult> {
    let Some(HostValue::String(dimension)) = arguments.first() else {
        return Err(type_error("canvas dimension name is required"));
    };
    let default = match dimension.as_str() {
        "width" => 300_u32,
        "height" => 150_u32,
        _ => return Err(type_error("invalid canvas dimension")),
    };
    Ok((dimension.as_str(), default))
}

/// The width/height IDL getter over the content attribute's value.
pub fn GetCanvasDimension(attribute: Option<&str>, default: u32) -> HostResult {
    let value = attribute
        .and_then(ParseCanvasDimension)
        // html_canvas_element.cc:842-859. The content
        // attribute remains untouched, but dimensions above
        // signed 31-bit range expose the element default.
        .filter(|value| *value <= i32::MAX as u32)
        .unwrap_or(default);
    webapi_bindings::host_result::value(HostValue::Number(f64::from(value)))
}

/// The width/height IDL setter's unsigned long conversion: the value to
/// store in the content attribute.
pub fn CanvasSetDimensionValue(arguments: &[HostValue], default: u32) -> Result<u32, HostResult> {
    let Some(HostValue::Number(value)) = arguments.get(1) else {
        return Err(type_error("canvas dimension value is required"));
    };
    if !value.is_finite() || *value < 0.0 || *value > u32::MAX as f64 {
        return Err(type_error("canvas dimension is outside unsigned long range"));
    }
    let value = *value as u32;
    // The IDL setter stores the dimension default for an unsigned
    // value outside Blink's 31-bit canvas range. Direct
    // setAttribute still preserves its original oversized text;
    // the getter branch above exposes the default in either case.
    Ok(if value > i32::MAX as u32 {
        default
    } else {
        value
    })
}

/// The content-attribute mutation the width/height setter emits.
pub fn CanvasSetDimensionMutation(
    receiver: HostObjectId,
    dimension: &str,
    value: u32,
) -> DOMMutation {
    DOMMutation {
        mutation_type: DOMMutationType::kSetAttribute,
        target_node_id: receiver,
        name: dimension.to_owned(),
        value: value.to_string(),
        ..Default::default()
    }
}

/// A converted getContext(contextId, options) call for a context type that
/// has a script face.
pub struct GetContextRequest<'a> {
    pub context_id: &'a str,
    pub context_type: canvas::CanvasContextType,
    pub attributes: canvas::CanvasContextCreationAttributesCore,
}

/// getContext() argument conversion. `Err` is the call's final result: a
/// TypeError, or null for an unknown context id and for context types
/// without a script binding (today everything but WebGL 1/2).
pub fn ParseGetContext(arguments: &[HostValue]) -> Result<GetContextRequest<'_>, HostResult> {
    let Some(HostValue::String(context_id)) = arguments.first() else {
        return Err(type_error("getContext requires a context identifier"));
    };
    let Some(context_type) = canvas::CanvasContextType::FromContextId(context_id) else {
        return Err(value(HostValue::Null(JavaScriptNull)));
    };
    if !matches!(
        context_type,
        canvas::CanvasContextType::WebGL1 | canvas::CanvasContextType::WebGL2
    ) {
        return Err(value(HostValue::Null(JavaScriptNull)));
    }
    let desynchronized = matches!(arguments.get(1), Some(HostValue::Boolean(true)));
    let attributes = canvas::CanvasContextCreationAttributesCore {
        desynchronized,
        desynchronized_specified: desynchronized,
        ..Default::default()
    };
    Ok(GetContextRequest {
        context_id: context_id.as_str(),
        context_type,
        attributes,
    })
}
