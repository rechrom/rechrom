//! Element's Animatable members and Document's animation members
//! (Chromium core/animation/animatable.idl, document_animation.idl and
//! DocumentOrShadowRoot::getAnimations at 6c1d401f): host members of the
//! generated Element / Document whose Animation and DocumentTimeline
//! objects are the animation area's. This area recognises the generated
//! calls and converts their arguments; the facade implements
//! [`AnimatableStore`] by handing them to `webapi_animation`
//! (Animatable::animate, Animatable::getAnimations,
//! DocumentAnimation::timeline, DocumentAnimations::getAnimations).

use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostResult, HostValue, JavaScriptExceptionKind,
    JavaScriptHostRuntime,
};
use std::rc::Rc;
use webapi_bindings::idl::WireUnionDictionary;
use webapi_bindings::wrapper_store::GeneratedCall;

/// The names of KeyframeAnimationOptions' members in Web IDL dictionary
/// order (inherited dictionaries first, each dictionary's own members
/// sorted by name; idl/keyframe_animation_options.idl and its parents), as
/// the generated bootstrap passes the dictionary branch of animate()'s
/// options union.
const KEYFRAME_ANIMATION_OPTIONS_MEMBERS: &[&str] = &[
    "delay",
    "direction",
    "duration",
    "easing",
    "endDelay",
    "fill",
    "iterationStart",
    "iterations",
    "composite",
    "iterationComposite",
    "pseudoElement",
    "id",
    "timeline",
];

/// The cross-area hand-off of the animation members (the facade's Window
/// store implements it over `webapi_animation`).
pub trait AnimatableStore: 'static {
    /// Animatable::animate on element `element`: `keyframes` is the script
    /// value, `options` a number, the KeyframeAnimationOptions record or
    /// undefined.
    fn Animate(
        &self,
        element: u64,
        keyframes: &HostValue,
        options: &HostValue,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult;
    /// Animatable::getAnimations on element `element`.
    fn ElementAnimations(&self, element: u64, subtree: bool) -> HostResult;
    /// DocumentAnimation::timeline of document `document`.
    fn DocumentTimeline(&self, document: u64) -> HostResult;
    /// DocumentOrShadowRoot::getAnimations of document `document`.
    fn DocumentAnimations(&self, document: u64) -> HostResult;
}

fn IllegalInvocation() -> HostResult {
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
}

/// The generated animate / getAnimations calls on an Element and the
/// timeline getter / getAnimations call on a Document, prepared as a
/// continuation with the realm runtime. `local` resolves a receiver to its
/// wrapper id; `is_element` / `is_document` are the receiver brand checks.
pub fn PrepareAnimatableMember<S: AnimatableStore>(
    store: &Rc<S>,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
    is_element: &dyn Fn(u64) -> bool,
    is_document: &dyn Fn(u64) -> bool,
) -> Option<HostContinuation> {
    match GeneratedCall::Read(call)? {
        GeneratedCall::Getter {
            receiver,
            interface: "Document",
            member: "timeline",
        } => {
            let document = local(receiver)?;
            if !is_document(document) {
                return Some(Box::new(|_| IllegalInvocation()));
            }
            let owner = store.clone();
            Some(Box::new(move |_| owner.DocumentTimeline(document)))
        }
        GeneratedCall::Operation {
            receiver,
            member: "animate",
            arguments,
        } => {
            let element = local(receiver)?;
            if !is_element(element) {
                return None;
            }
            let keyframes = arguments.first().cloned().unwrap_or_default();
            let options = WireUnionDictionary(
                arguments.get(1..).unwrap_or(&[]),
                KEYFRAME_ANIMATION_OPTIONS_MEMBERS,
            );
            let owner = store.clone();
            Some(Box::new(move |runtime| {
                owner.Animate(element, &keyframes, &options, runtime)
            }))
        }
        GeneratedCall::Operation {
            receiver,
            member: "getAnimations",
            arguments,
        } => {
            let id = local(receiver)?;
            let owner = store.clone();
            if is_element(id) {
                // GetAnimationsOptions: one slot, `subtree`.
                let subtree = matches!(arguments.first(), Some(HostValue::Boolean(true)));
                return Some(Box::new(move |_| owner.ElementAnimations(id, subtree)));
            }
            if is_document(id) {
                return Some(Box::new(move |_| owner.DocumentAnimations(id)));
            }
            None
        }
        _ => None,
    }
}
