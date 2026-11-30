// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/dom/events, core/events, core/timing and
// core/css (media_query_list_event*.idl) at the pinned revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15;
// keyboard_event.idl is a marked subset) into $OUT_DIR/webidl.rs and the
// bootstrap installation of the bound interfaces into $OUT_DIR/webidl.js.
//
// `native` members are implemented by this area (`script_event_binding`,
// `event_target_binding`). Members in neither list keep their hand-written
// bootstrap script (MouseEvent.fromElement / toElement) or are not exposed
// yet (EventTarget.when: no Observable; UIEvent.pseudoTarget: runtime
// feature off). InputEvent stays hand-written: its StaticRange is a script
// object, so InputEventInit.targetRanges and getTargetRanges cannot cross
// as generated interface values yet.
use webidl_codegen::Binding;

fn main() {
    webidl_codegen::GenerateBindings(&[
        Binding {
            interface: "EventTarget",
            native: &[
                "constructor", "addEventListener", "removeEventListener", "dispatchEvent",
            ],
            host: &[],
        },
        Binding {
            interface: "Event",
            native: &[
                "constructor", "type", "target", "currentTarget", "composedPath", "eventPhase",
                "stopPropagation", "stopImmediatePropagation", "bubbles", "cancelable",
                "preventDefault", "defaultPrevented", "composed", "isTrusted", "timeStamp",
                "initEvent", "srcElement", "returnValue", "cancelBubble",
            ],
            host: &[],
        },
        Binding {
            interface: "CustomEvent",
            native: &["constructor", "detail", "initCustomEvent"],
            host: &[],
        },
        Binding {
            interface: "UIEvent",
            native: &[
                "constructor", "view", "detail", "sourceCapabilities", "initUIEvent", "which",
            ],
            host: &[],
        },
        Binding {
            interface: "MouseEvent",
            native: &[
                "constructor", "screenX", "screenY", "clientX", "clientY", "ctrlKey", "shiftKey",
                "altKey", "metaKey", "button", "buttons", "relatedTarget", "getModifierState",
                "initMouseEvent", "pageX", "pageY", "x", "y", "offsetX", "offsetY", "movementX",
                "movementY", "layerX", "layerY",
            ],
            host: &[],
        },
        Binding {
            interface: "KeyboardEvent",
            native: &[
                "key", "code", "location", "ctrlKey", "shiftKey", "altKey", "metaKey", "repeat",
                "isComposing", "getModifierState", "charCode", "keyCode",
            ],
            host: &[],
        },
        // Wave B2 (`script_event_binding::event_init_events`): plain-valued
        // Event subclasses over the translated Blink Events. Their
        // constructors run through the facade's existing events-area
        // `__idlConstruct` arm; HashChangeEvent's interface object is still
        // replaced by the window_webidl.js class until that block is
        // deleted.
        Binding {
            interface: "ProgressEvent",
            native: &["constructor", "lengthComputable", "loaded", "total"],
            host: &[],
        },
        Binding {
            interface: "MediaQueryListEvent",
            native: &["constructor", "media", "matches"],
            host: &[],
        },
        Binding {
            interface: "PageTransitionEvent",
            native: &["constructor", "persisted"],
            host: &[],
        },
        Binding {
            interface: "HashChangeEvent",
            native: &["constructor", "oldURL", "newURL"],
            host: &[],
        },
    ]);
}
