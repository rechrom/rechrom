// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/html and core/dom at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; each file's header names its
// webidl_codegen adaptations) into $OUT_DIR/webidl.rs and the bootstrap
// installation of the bound interfaces into $OUT_DIR/webidl.js.
//
// `native` members are implemented by `bindings::HTMLElementBinding` (the
// [Reflect] attributes by the generated defaults over its
// `R::Reflection`, `GenerateReflectingBindings`); `host` members are
// installed by the generated bootstrap but still answered by the facade's
// dispatch (focus / blur and form submission through the Page doors, the
// CSSOM View offsets, the form and options collections, the frame owner's
// browsing context, the template content, the ValidityState wrappers).
// Members in neither list are not exposed yet; members behind a runtime
// feature Chromium does not ship stay unbound. The [HTMLConstructor]
// constructors are generated (constructHTMLElement); the GlobalEventHandlers
// and DocumentAndElementEventHandlers attributes of HTMLElement are the
// generator's EventHandler attributes.
use webidl_codegen::Binding;

const VALIDATION: [&str; 5] = [
    "willValidate",
    "validationMessage",
    "checkValidity",
    "reportValidity",
    "setCustomValidity",
];

// TextControlElement's selection members (text_control_element.cc), on
// HTMLInputElement and HTMLTextAreaElement.
const SELECTION: [&str; 5] = [
    "select",
    "selectionStart",
    "selectionEnd",
    "selectionDirection",
    "setSelectionRange",
];

// HTMLFormControlElement's form submission attributes.
const FORM_SUBMISSION: [&str; 3] = ["formAction", "formEnctype", "formMethod"];

fn main() {
    let input: Vec<&'static str> = [
        "accept", "alt", "dirName", "formTarget", "max", "min", "name", "pattern",
        "placeholder", "step", "defaultValue", "align", "useMap", "defaultChecked",
        "disabled", "formNoValidate", "multiple", "readOnly", "required", "webkitdirectory",
        "incremental", "checked", "indeterminate", "value", "form", "type", "src",
    ]
    .into_iter()
    .chain(VALIDATION)
    .chain(SELECTION)
    .chain(FORM_SUBMISSION)
    .collect();
    let select: Vec<&'static str> = [
        "disabled", "multiple", "required", "name", "form", "type", "item", "namedItem",
        "selectedIndex", "value",
    ]
    .into_iter()
    .chain(VALIDATION)
    .collect();
    let text_area: Vec<&'static str> = [
        "cols", "dirName", "disabled", "form", "name", "placeholder", "readOnly", "required",
        "rows", "wrap", "type", "defaultValue", "value", "textLength",
    ]
    .into_iter()
    .chain(VALIDATION)
    .chain(SELECTION)
    .collect();
    let button: Vec<&'static str> = [
        "disabled", "form", "formNoValidate", "formTarget", "name", "type", "value",
    ]
    .into_iter()
    .chain(VALIDATION)
    .chain(FORM_SUBMISSION)
    .collect();
    webidl_codegen::GenerateReflectingBindings(&[
        // html_element.idl (with the HTMLOrSVGOrMathMLElement mixin).
        Binding {
            interface: "HTMLElement",
            native: &[
                "title", "lang", "dir", "hidden", "inert", "accessKey", "popover",
                "togglePopover", "showPopover", "hidePopover", "nonce", "autofocus",
            ],
            host: &[
                "offsetTop", "offsetLeft", "offsetWidth", "offsetHeight", "focus", "blur",
            ],
        },
        Binding {
            interface: "HTMLInputElement",
            native: input.leak(),
            host: &["validity"],
        },
        Binding {
            interface: "HTMLOptionElement",
            native: &[
                "disabled", "form", "label", "defaultSelected", "selected", "value", "text",
                "index",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLSelectElement",
            native: select.leak(),
            host: &["options", "validity"],
        },
        // HTMLSelectElement.options' collection (the facade's live
        // collection table): HTMLCollection's members only.
        Binding {
            interface: "HTMLOptionsCollection",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "HTMLTextAreaElement",
            native: text_area.leak(),
            host: &["validity"],
        },
        Binding {
            interface: "HTMLButtonElement",
            native: button.leak(),
            host: &["validity"],
        },
        Binding {
            interface: "HTMLFormElement",
            native: &[
                "acceptCharset", "action", "autocomplete", "enctype", "encoding", "method",
                "name", "noValidate", "target", "rel", "checkValidity", "reportValidity",
            ],
            host: &["elements", "length", "submit", "requestSubmit"],
        },
        Binding {
            interface: "HTMLLabelElement",
            native: &["form", "htmlFor", "control"],
            host: &[],
        },
        Binding {
            interface: "ValidityState",
            native: &[
                "valueMissing", "typeMismatch", "patternMismatch", "tooLong", "tooShort",
                "rangeUnderflow", "rangeOverflow", "stepMismatch", "badInput", "customError",
                "valid",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLDialogElement",
            native: &["open", "showModal", "close"],
            host: &[],
        },
        Binding {
            interface: "HTMLDetailsElement",
            native: &["open", "name"],
            host: &[],
        },
        Binding {
            interface: "HTMLImageElement",
            native: &[
                "alt", "src", "srcset", "sizes", "useMap", "isMap", "name", "align", "border",
                "complete", "naturalWidth", "naturalHeight", "currentSrc", "Image",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLPreElement",
            native: &["width"],
            host: &[],
        },
        Binding {
            interface: "HTMLScriptElement",
            native: &[
                "src", "type", "noModule", "charset", "async", "defer", "crossOrigin", "text",
                "referrerPolicy", "fetchPriority", "event", "htmlFor", "integrity",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLStyleElement",
            native: &["media", "type"],
            host: &[],
        },
        Binding {
            interface: "HTMLLinkElement",
            native: &[
                "disabled", "href", "crossOrigin", "rel", "media", "hreflang", "type", "as",
                "referrerPolicy", "fetchPriority", "imageSrcset", "imageSizes", "charset",
                "rev", "target", "integrity",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLMetaElement",
            native: &["name", "httpEquiv", "content", "media", "scheme"],
            host: &[],
        },
        Binding {
            interface: "HTMLIFrameElement",
            native: &[
                "src", "srcdoc", "name", "allowFullscreen", "width", "height",
                "referrerPolicy", "csp", "allow", "loading", "align", "scrolling",
                "frameBorder", "longDesc", "marginHeight", "marginWidth",
            ],
            host: &["sandbox", "contentDocument", "contentWindow"],
        },
        Binding {
            interface: "HTMLTemplateElement",
            native: &[
                "shadowRootMode", "shadowRootDelegatesFocus", "shadowRootClonable",
                "shadowRootSerializable",
            ],
            host: &["content"],
        },
        Binding {
            interface: "HTMLSlotElement",
            native: &["name", "assignedNodes", "assignedElements", "assign"],
            host: &[],
        },
        Binding {
            interface: "HTMLHeadingElement",
            native: &["align"],
            host: &[],
        },
        Binding {
            interface: "HTMLDivElement",
            native: &["align"],
            host: &[],
        },
        Binding {
            interface: "HTMLLIElement",
            native: &["value", "type"],
            host: &[],
        },
        // html_anchor_element.idl with HTMLHyperlinkElementUtils and
        // HyperlinkElementUtils (`anchor_element`).
        Binding {
            interface: "HTMLAnchorElement",
            native: &[
                "download", "ping", "rel", "referrerPolicy", "text", "coords", "charset",
                "name", "rev", "shape", "href", "toString", "target", "origin", "protocol",
                "username", "password", "host", "hostname", "port", "pathname", "search",
                "hash", "hreflang", "type",
            ],
            host: &[],
        },
        // `media_element`: Rechrom has no media pipeline; play / pause /
        // paused stay bootstrap script.
        Binding {
            interface: "HTMLMediaElement",
            native: &[
                "src", "currentSrc", "crossOrigin", "networkState", "load", "canPlayType",
                "readyState", "seeking", "duration", "ended", "autoplay", "loop", "controls",
                "defaultMuted",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLVideoElement",
            native: &["width", "height", "videoWidth", "videoHeight", "poster", "playsInline"],
            host: &[],
        },
        Binding {
            interface: "HTMLAudioElement",
            native: &["Audio"],
            host: &[],
        },
        // Wave B2, routed (`close_watcher::CloseWatcherBinding` over the
        // Window's store and the CloseWatcherHost door; the facade's
        // `PrepareCloseWatcherMember`).
        // oncancel / onclose are generated EventHandler attributes.
        Binding {
            interface: "CloseWatcher",
            native: &["constructor", "requestClose", "close", "destroy"],
            host: &[],
        },
        // Wave B2, prepared (`custom_element_registry`, core/html/custom over
        // dom's definitions and the realm's CustomElementScriptRegistry).
        // window_webidl.js's CustomElementRegistry class and its
        // `customElements` instance still answer script.
        Binding {
            interface: "CustomElementRegistry",
            native: &[
                "constructor", "define", "get", "getName", "whenDefined", "upgrade",
                "initialize",
            ],
            host: &[],
        },
    ]);
}
