//! HTMLCanvasElement script members (Blink core/html/canvas/html_canvas_element.cc,
//! html_canvas_element.idl): width/height reflection and getContext()
//! argument conversion, behind the generated HTMLCanvasElement
//! (`bindings`); the facade answers the `getContext` host member and emits
//! the attribute mutation.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use javascript::javascript_runtime::{HostObjectId, HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::{type_error, value};

/// HTML's non-negative-integer parser used by canvas width/height reflection.
pub fn ParseCanvasDimension(input: &str) -> Option<u32> {
    canvas::ParseCanvasDimension(input)
}

/// html_canvas_element.h kDefaultCanvasWidth / kDefaultCanvasHeight.
pub const DEFAULT_CANVAS_WIDTH: u32 = 300;
pub const DEFAULT_CANVAS_HEIGHT: u32 = 150;

/// The width/height IDL getter's value over the content attribute's value.
pub fn CanvasDimensionValue(attribute: Option<&str>, default: u32) -> u32 {
    attribute
        .and_then(ParseCanvasDimension)
        // html_canvas_element.cc:842-859. The content
        // attribute remains untouched, but dimensions above
        // signed 31-bit range expose the element default.
        .filter(|value| *value <= i32::MAX as u32)
        .unwrap_or(default)
}

/// The value the width/height IDL setter stores in the content attribute
/// (Element::SetUnsignedIntegralAttribute): the dimension default for an
/// unsigned value outside Blink's 31-bit canvas range.
pub fn CanvasStoredDimension(value: u32, default: u32) -> u32 {
    if value > i32::MAX as u32 {
        default
    } else {
        value
    }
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

/// getContext() argument conversion: `arguments` are the context id, then
/// the converted CanvasContextCreationAttributesModule members
/// `desynchronized` and `alpha`. `Err` is the call's final result: a
/// TypeError, or null for an unknown context id and for context types
/// without a script binding (everything but 2D, WebGL 1/2 and
/// bitmaprenderer).
pub fn ParseGetContext(arguments: &[HostValue]) -> Result<GetContextRequest<'_>, HostResult> {
    let Some(HostValue::String(context_id)) = arguments.first() else {
        return Err(type_error("getContext requires a context identifier"));
    };
    let Some(context_type) = canvas::CanvasContextType::FromContextId(context_id) else {
        return Err(value(HostValue::Null(JavaScriptNull)));
    };
    if !matches!(
        context_type,
        canvas::CanvasContextType::Canvas2D
            | canvas::CanvasContextType::WebGL1
            | canvas::CanvasContextType::WebGL2
            | canvas::CanvasContextType::BitmapRenderer
    ) {
        return Err(value(HostValue::Null(JavaScriptNull)));
    }
    let desynchronized = matches!(arguments.get(1), Some(HostValue::Boolean(true)));
    // CanvasContextCreationAttributesModule.alpha defaults to true.
    let alpha = !matches!(arguments.get(2), Some(HostValue::Boolean(false)));
    let attributes = canvas::CanvasContextCreationAttributesCore {
        alpha,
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
