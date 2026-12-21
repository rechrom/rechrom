// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/dom/events, core/events, core/timing and
// core/css (media_query_list_event*.idl) at the pinned revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15;
// pointer_event*.idl are core/events' copies, unmodified; the UI Events,
// clipboard, form, storage, websockets, view-transition and display-lock
// Event interfaces are copies of their core/events, core/input,
// core/html/forms, modules/storage, modules/websockets,
// core/view_transition, core/scroll and core/display_lock files, each
// adaptation marked "Rechrom:") into $OUT_DIR/webidl.rs and the
// bootstrap installation of the bound interfaces into $OUT_DIR/webidl.js.
//
// `native` members are implemented by this area (`script_event_binding`,
// `event_target_binding`). Members in neither list are not exposed
// yet (EventTarget.when: no Observable; UIEvent.pseudoTarget: runtime
// feature off). InputEvent reads its StaticRanges through the facade's
// EventBindingHost (the DOM area's wrappers); the DataTransfer family
// (`data_transfer`) runs over the Window store.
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
                "movementY", "layerX", "layerY", "fromElement", "toElement",
            ],
            host: &[],
        },
        Binding {
            interface: "KeyboardEvent",
            native: &[
                "constructor", "key", "code", "location", "ctrlKey", "shiftKey", "altKey",
                "metaKey", "repeat", "isComposing", "getModifierState", "initKeyboardEvent",
                "charCode", "keyCode",
            ],
            host: &[],
        },
        // The UI Events, clipboard, form and lifecycle Event subclasses
        // (`script_event_binding::ui_event_interfaces`) over the translated
        // Blink Events the Interaction engine dispatches (WheelEvent from
        // MouseWheelEventManager, CompositionEvent from the
        // InputMethodController, DragEvent from MouseEventManager's drag
        // steps, ClipboardEvent from the Editor's clipboard commands,
        // SubmitEvent from HTMLFormElement, TextEvent from the
        // EventHandler's text input, TouchEvent from TouchEventManager).
        // StorageEvent, CloseEvent, BeforeUnloadEvent, PageRevealEvent,
        // PageSwapEvent and ContentVisibilityAutoStateChangeEvent have no
        // native dispatcher yet: their objects are script-created.
        Binding {
            interface: "WheelEvent",
            native: &[
                "constructor", "deltaX", "deltaY", "deltaZ", "deltaMode", "momentum",
                "wheelDeltaX", "wheelDeltaY", "wheelDelta",
            ],
            host: &[],
        },
        Binding {
            interface: "CompositionEvent",
            native: &["constructor", "data", "initCompositionEvent"],
            host: &[],
        },
        Binding {
            interface: "DragEvent",
            native: &["constructor", "dataTransfer"],
            host: &[],
        },
        Binding {
            interface: "ClipboardEvent",
            native: &["constructor", "clipboardData"],
            host: &[],
        },
        Binding {
            interface: "SubmitEvent",
            native: &["constructor", "submitter"],
            host: &[],
        },
        Binding {
            interface: "TextEvent",
            native: &["data", "initTextEvent"],
            host: &[],
        },
        Binding {
            interface: "TouchEvent",
            native: &[
                "constructor", "touches", "targetTouches", "changedTouches", "altKey", "metaKey",
                "ctrlKey", "shiftKey",
            ],
            host: &[],
        },
        // Touch / TouchList wrappers live in the Window store (`touch`).
        Binding {
            interface: "Touch",
            native: &[
                "constructor", "identifier", "target", "screenX", "screenY", "clientX",
                "clientY", "pageX", "pageY", "radiusX", "radiusY", "rotationAngle", "force",
            ],
            host: &[],
        },
        Binding {
            interface: "TouchList",
            native: &["length", "item"],
            host: &[],
        },
        Binding {
            interface: "StorageEvent",
            native: &[
                "constructor", "key", "oldValue", "newValue", "url", "storageArea",
                "initStorageEvent",
            ],
            host: &[],
        },
        Binding {
            interface: "CloseEvent",
            native: &["constructor", "wasClean", "code", "reason"],
            host: &[],
        },
        Binding {
            interface: "BeforeUnloadEvent",
            native: &["returnValue"],
            host: &[],
        },
        Binding {
            interface: "CommandEvent",
            native: &["constructor", "source", "command"],
            host: &[],
        },
        Binding {
            interface: "SecurityPolicyViolationEvent",
            native: &[
                "constructor", "documentURI", "referrer", "blockedURI", "violatedDirective",
                "effectiveDirective", "originalPolicy", "disposition", "sourceFile", "statusCode",
                "lineNumber", "columnNumber", "sample",
            ],
            host: &[],
        },
        Binding {
            interface: "SnapEvent",
            native: &["snapTargetBlock", "snapTargetInline"],
            host: &[],
        },
        Binding {
            interface: "PageRevealEvent",
            native: &["constructor", "viewTransition"],
            host: &[],
        },
        Binding {
            interface: "PageSwapEvent",
            native: &["constructor", "viewTransition", "activation"],
            host: &[],
        },
        Binding {
            interface: "ContentVisibilityAutoStateChangeEvent",
            native: &["constructor", "skipped"],
            host: &[],
        },
        // Wave B2 (`script_event_binding::event_init_events`): plain-valued
        // Event subclasses over the translated Blink Events. Their
        // constructors run through the facade's existing events-area
        // `__idlConstruct` arm; the trusted ProgressEvent / MediaQueryListEvent
        // come from `CreateProgressEvent` / `CreateMediaQueryListEvent`.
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
        // Group 9c: the trusted `finish` / `cancel` event of an Animation
        // comes from `CreateAnimationPlaybackEvent`.
        Binding {
            interface: "AnimationPlaybackEvent",
            native: &["constructor", "currentTime", "timelineTime"],
            host: &[],
        },
        // TransitionEvent / AnimationEvent (transition_event.idl,
        // animation_event.idl): the trusted events of CSS transitions and
        // animations are created by the Window's animation-frame event step
        // (Document::EnqueueAnimationFrameEvent records).
        Binding {
            interface: "TransitionEvent",
            native: &["constructor", "propertyName", "elapsedTime", "pseudoElement"],
            host: &[],
        },
        Binding {
            interface: "AnimationEvent",
            native: &["constructor", "animationName", "elapsedTime", "pseudoElement"],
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
        // FocusEvent (focus_event.idl) over the translated FocusEvent that
        // Element::DispatchFocusEvent / DispatchFocusInEvent create with the
        // other element as relatedTarget.
        Binding {
            interface: "FocusEvent",
            native: &["constructor", "relatedTarget"],
            host: &[],
        },
        // PointerEvent (pointer_event.idl) over the translated PointerEvent
        // that PointerEventManager / PointerEventFactory dispatch for
        // pointerdown / pointermove / pointerup / click / ... (its wrapper
        // type, pointer_event.h:19 DEFINE_WRAPPERTYPEINFO, is PointerEvent
        // although it inherits MouseEvent::InterfaceName).
        Binding {
            interface: "PointerEvent",
            native: &[
                "constructor", "pointerId", "width", "height", "pressure", "tiltX", "tiltY",
                "azimuthAngle", "altitudeAngle", "tangentialPressure", "twist", "pointerType",
                "isPrimary", "persistentDeviceId", "getCoalescedEvents", "getPredictedEvents",
            ],
            host: &[],
        },
        // ToggleEvent (toggle_event.idl) over the translated ToggleEvent of
        // details / popover / dialog toggles. `source` (Element?) is not
        // exposed yet.
        Binding {
            interface: "ToggleEvent",
            native: &["constructor", "oldState", "newState"],
            host: &[],
        },
        // Group 8: InputEvent (`script_event_binding`) and the DataTransfer
        // family over the Window store (`data_transfer`). DataTransfer.types
        // (a cached frozen array) and setDragImage (the Page's doors) are
        // facade host members.
        Binding {
            interface: "InputEvent",
            native: &[
                "constructor", "data", "isComposing", "inputType", "dataTransfer",
                "getTargetRanges",
            ],
            host: &[],
        },
        Binding {
            interface: "DataTransfer",
            native: &[
                "constructor", "dropEffect", "effectAllowed", "items", "getData", "setData",
                "clearData", "files",
            ],
            host: &["types", "setDragImage"],
        },
        Binding {
            interface: "DataTransferItemList",
            native: &["length", "item", "add", "remove", "clear"],
            host: &[],
        },
        Binding {
            interface: "DataTransferItem",
            native: &["kind", "type", "getAsString", "getAsFile"],
            host: &[],
        },
        Binding {
            interface: "FileList",
            native: &["item", "length"],
            host: &[],
        },
        Binding {
            interface: "InputDeviceCapabilities",
            native: &["constructor", "firesTouchEvents"],
            host: &[],
        },
    ]);
}
