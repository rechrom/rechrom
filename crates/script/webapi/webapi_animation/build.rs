// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/animation at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; adaptations are named in each
// file's header) into $OUT_DIR/webidl.rs and the bootstrap installation of
// the bound interfaces into $OUT_DIR/webidl.js.
//
// Every bound member is native (`bindings`): the members run over the
// Window store's Animation / KeyframeEffect / DocumentTimeline objects and
// the Document's AnimationEngine. Element.animate / getAnimations and
// Document.timeline / getAnimations are the DOM area's (animatable.idl,
// document_animation.idl in webapi_dom), handed to this area by the facade.
use webidl_codegen::Binding;

fn main() {
    webidl_codegen::GenerateBindings(&[
        Binding {
            interface: "Animation",
            native: &[
                "constructor", "effect", "timeline", "startTime", "currentTime", "playbackRate",
                "playState", "replaceState", "pending", "commitStyles", "finish", "play", "pause",
                "reverse", "updatePlaybackRate", "persist", "id", "cancel", "finished", "ready",
            ],
            host: &[],
        },
        // CSSAnimation / CSSTransition (css/css_animation.idl,
        // css_transition.idl): the CSS engine's animations as Animation
        // objects; their Animation members dispatch on Animation.
        Binding {
            interface: "CSSAnimation",
            native: &["animationName"],
            host: &[],
        },
        Binding {
            interface: "CSSTransition",
            native: &["transitionProperty"],
            host: &[],
        },
        Binding {
            interface: "AnimationEffect",
            native: &["getTiming", "getComputedTiming", "updateTiming"],
            host: &[],
        },
        Binding {
            interface: "KeyframeEffect",
            native: &[
                "constructor", "target", "pseudoElement", "composite", "getKeyframes",
                "setKeyframes",
            ],
            host: &[],
        },
        Binding {
            interface: "AnimationTimeline",
            native: &["currentTime", "duration"],
            host: &[],
        },
        Binding {
            interface: "DocumentTimeline",
            native: &["constructor"],
            host: &[],
        },
    ]);
}
