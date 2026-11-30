//! The native half of a sampled Web Animations keyframe effect, moved from
//! the `animationSample` arm of `DOMJavaScriptBindings::CallDOMService` in
//! crates/webapi/webapi/src/dom_bindings/services.rs. The Animation /
//! KeyframeEffect bindings themselves are the bootstrap script
//! (`webapi_bindings` animation_webidl.js); this entry parses the effect's
//! interpolated CSS declaration block (Blink core/css
//! CSSParser::ParseDeclarationList) and hands it to the Page through
//! `doors::SampleAnimation`.

use std::cell::RefCell;

use dom::DOM;
use javascript::javascript_runtime::{HostObjectId, HostResult, HostValue};
use webapi_bindings::host_result::type_error;

use crate::doors::SampleAnimation;

// cpp: webapi/dom_bindings.cc:562-569
pub fn Sample(
    document_owner: &RefCell<DOM>,
    receiver: HostObjectId,
    arguments: &[HostValue],
    sample_animation: Option<&mut SampleAnimation>,
) -> HostResult {
    let mut trace = browser_tracing::span("animation", "AnimationSampleHost");
    let [HostValue::Number(effect), HostValue::Number(time), HostValue::String(text)] = arguments
    else {
        return type_error("Invalid animation sample");
    };
    if document_owner
        .borrow()
        .GetDocument()
        .FindNodeById(receiver)
        .is_none()
    {
        return type_error("Invalid animation sample");
    }
    let declarations = style::ParseCSSDeclarationList(text);
    trace.set("declarations", declarations.len() as f64);
    if let Some(sample) = sample_animation {
        sample(receiver, *effect as u64, *time, declarations);
    }
    HostResult::default()
}
