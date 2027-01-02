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
// browsing context, the ValidityState wrappers).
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
const SELECTION: [&str; 6] = [
    "select",
    "selectionStart",
    "selectionEnd",
    "selectionDirection",
    "setSelectionRange",
    // setRangeText's value write and selection update
    // (`text_control_selection::RunSetRangeText`).
    "setRangeText",
];

// HTMLFormControlElement's form submission attributes.
const FORM_SUBMISSION: [&str; 3] = ["formAction", "formEnctype", "formMethod"];

// The PopoverTargetAttributes mixin (core/dom/popover_target_attributes.idl)
// of HTMLButtonElement and HTMLInputElement (`popover_target_attributes`).
const POPOVER_TARGET: [&str; 2] = ["popoverTargetElement", "popoverTargetAction"];

fn main() {
    let input: Vec<&'static str> = [
        "accept", "alt", "dirName", "formTarget", "max", "min", "name", "pattern",
        "placeholder", "step", "defaultValue", "align", "useMap", "defaultChecked",
        "disabled", "formNoValidate", "multiple", "readOnly", "required", "webkitdirectory",
        "incremental", "checked", "indeterminate", "value", "form", "type", "src",
        "autocomplete", "list",
        // InputType::StepUp over the live element
        // (`input_element::StepUp`, `interaction::forms::StepUpControl`).
        "stepUp", "stepDown",
    ]
    .into_iter()
    .chain(VALIDATION)
    .chain(SELECTION)
    .chain(FORM_SUBMISSION)
    .chain(POPOVER_TARGET)
    .collect();
    let select: Vec<&'static str> = [
        "disabled", "multiple", "required", "name", "form", "type", "item", "namedItem",
        "selectedIndex", "value", "autocomplete",
    ]
    .into_iter()
    .chain(VALIDATION)
    .collect();
    let text_area: Vec<&'static str> = [
        "cols", "dirName", "disabled", "form", "name", "placeholder", "readOnly", "required",
        "rows", "wrap", "type", "defaultValue", "value", "textLength", "autocomplete",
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
    .chain(POPOVER_TARGET)
    .collect();
    let field_set: Vec<&'static str> = ["disabled", "form", "name", "type"]
        .into_iter()
        .chain(VALIDATION)
        .collect();
    let object: Vec<&'static str> = [
        "data", "type", "name", "useMap", "form", "width", "height", "align", "archive", "code",
        "declare", "hspace", "standby", "vspace", "codeBase", "codeType", "border",
    ]
    .into_iter()
    .chain(VALIDATION)
    .collect();
    let output: Vec<&'static str> = ["form", "name", "type", "defaultValue", "value"]
        .into_iter()
        .chain(VALIDATION)
        .collect();
    let core = &[
        // html_element.idl (with the HTMLOrSVGOrMathMLElement mixin).
        Binding {
            interface: "HTMLElement",
            native: &[
                "title", "lang", "dir", "hidden", "inert", "accessKey", "popover",
                "togglePopover", "showPopover", "hidePopover", "nonce", "autofocus", "tabIndex",
                // ElementContentEditable (html_element.cc:1204-1235,
                // 3666-3668) over the DOM owner's contenteditable attribute.
                "contentEditable", "isContentEditable",
            ],
            host: &[
                "offsetParent", "offsetTop", "offsetLeft", "offsetWidth", "offsetHeight", "focus",
                "blur",
                "style", "attachInternals", "dataset",
                // HTMLElement::click (the Page's simulated click) and
                // innerText (the Page's ElementInnerTextCollector; the
                // setter is `html_element_text::SetInnerText`); outerText
                // (the same getter; `html_element_text::SetOuterText`).
                "click", "innerText", "outerText",
            ],
        },
        Binding {
            interface: "HTMLInputElement",
            native: input.leak(),
            // showPicker: the facade reads the frame's transient user
            // activation (`input_element::ShowPicker`). files: the
            // element's FileList, whose wrappers live in the events area
            // (the facade's `InputFilesOf` / `SetInputFiles`).
            host: &["validity", "labels", "showPicker", "files"],
        },
        Binding {
            interface: "HTMLOptionElement",
            native: &[
                "disabled", "form", "label", "defaultSelected", "selected", "value", "text",
                "index",
                // [LegacyFactoryFunction=Option(...)]
                // (HTMLOptionElement::CreateForJSConstructor).
                "Option",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLSelectElement",
            // `options`: the element's cached HTMLOptionsCollection, a
            // deferred `HTMLOperation::LiveCollection` (the facade's live
            // collection table).
            native: [select, vec!["options"]].concat().leak(),
            // add / remove (html_select_element.cc:246-288): the
            // `options_collection` mutators over this select, as the
            // options collection's.
            // length: the facade's option count and
            // `options_collection::SetLength` (html_select_element.cc
            // length / setLength).
            host: &["validity", "labels", "add", "remove", "length"],
        },
        // HTMLSelectElement.options' collection (the facade's live
        // collection table): the length setter, add and remove run
        // `options_collection` over the owner select
        // (html_options_collection.cc:73-109); the indexed setter is the
        // facade's property write on the wrapper.
        Binding {
            interface: "HTMLOptionsCollection",
            native: &[],
            // html_options_collection.cc:83-89. Both accessors call the
            // owner select's generated selectedIndex implementation.
            host: &["length", "add", "remove", "selectedIndex"],
        },
        Binding {
            interface: "HTMLTextAreaElement",
            native: text_area.leak(),
            host: &["validity", "labels"],
        },
        Binding {
            interface: "HTMLButtonElement",
            native: button.leak(),
            host: &["validity", "labels"],
        },
        Binding {
            interface: "HTMLFormElement",
            native: &[
                "acceptCharset", "action", "autocomplete", "enctype", "encoding", "method",
                "name", "noValidate", "target", "rel", "checkValidity", "reportValidity",
            ],
            host: &["elements", "length", "submit", "requestSubmit", "reset", "relList"],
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
            native: &["open", "returnValue", "showModal", "close"],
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
                // width / height: the setters and the no-LayoutObject getter
                // branch; the facade answers a rendered image's
                // LayoutBoxWidth / LayoutBoxHeight first.
                "width", "height",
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
            host: &["blocking"],
        },
        Binding {
            interface: "HTMLStyleElement",
            native: &["media", "type"],
            host: &["sheet", "blocking"],
        },
        Binding {
            interface: "HTMLLinkElement",
            native: &[
                "disabled", "href", "crossOrigin", "rel", "media", "hreflang", "type", "as",
                "referrerPolicy", "fetchPriority", "imageSrcset", "imageSizes", "charset",
                "rev", "target", "integrity",
            ],
            // relList / sizes / blocking: the element's DOMTokenLists over
            // rel / sizes / blocking (the facade's token lists).
            host: &["sheet", "relList", "sizes", "blocking"],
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
                "content", "shadowRootMode", "shadowRootDelegatesFocus", "shadowRootClonable",
                "shadowRootSerializable",
            ],
            host: &[],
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
            host: &["relList"],
        },
        // `media_element`: the reflected attributes. The playback members
        // (currentSrc, networkState, load, canPlayType, readyState, seeking,
        // duration, ended, paused, play, pause and the members this IDL copy
        // omits) are the Window bootstrap's `media_element.js` over the
        // `html_media_element` algorithms.
        Binding {
            interface: "HTMLMediaElement",
            native: &["src", "crossOrigin", "autoplay", "loop", "controls", "defaultMuted"],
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
        // Group 7b: the remaining element interfaces the HTML parser creates
        // (html_tag_names.json5), each with its [Reflect] attributes and the
        // members `other_elements` implements.
        Binding {
            interface: "HTMLAreaElement",
            native: &[
                "alt", "coords", "download", "shape", "ping", "rel", "referrerPolicy", "noHref",
                "href", "toString", "target", "origin", "protocol", "username", "password",
                "host", "hostname", "port", "pathname", "search", "hash",
            ],
            host: &["relList"],
        },
        Binding {
            interface: "HTMLBaseElement",
            native: &["href", "target"],
            host: &[],
        },
        Binding {
            interface: "HTMLBodyElement",
            native: &["text", "link", "vLink", "aLink", "bgColor", "background"],
            host: &[],
        },
        Binding {
            interface: "HTMLBRElement",
            native: &["clear"],
            host: &[],
        },
        Binding {
            interface: "HTMLDataElement",
            native: &["value"],
            host: &[],
        },
        Binding {
            interface: "HTMLDataListElement",
            native: &["options"],
            host: &[],
        },
        Binding {
            interface: "HTMLDListElement",
            native: &["compact"],
            host: &[],
        },
        Binding {
            interface: "HTMLEmbedElement",
            native: &["src", "type", "width", "height", "align", "name"],
            host: &[],
        },
        Binding {
            interface: "HTMLFieldSetElement",
            native: field_set.leak(),
            host: &["validity"],
        },
        Binding {
            interface: "HTMLFontElement",
            native: &["color", "face", "size"],
            host: &[],
        },
        Binding {
            interface: "HTMLHeadElement",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "HTMLHRElement",
            native: &["align", "color", "noShade", "size", "width"],
            host: &[],
        },
        Binding {
            interface: "HTMLHtmlElement",
            native: &["version"],
            host: &[],
        },
        Binding {
            interface: "HTMLLegendElement",
            native: &["form", "align"],
            host: &[],
        },
        Binding {
            interface: "HTMLMapElement",
            native: &["name"],
            host: &[],
        },
        Binding {
            interface: "HTMLMenuElement",
            native: &["compact"],
            host: &[],
        },
        Binding {
            interface: "HTMLMeterElement",
            native: &["value", "min", "max", "low", "high", "optimum"],
            host: &["labels"],
        },
        Binding {
            interface: "HTMLModElement",
            native: &["cite", "dateTime"],
            host: &[],
        },
        Binding {
            interface: "HTMLObjectElement",
            native: object.leak(),
            host: &["validity"],
        },
        Binding {
            interface: "HTMLOListElement",
            native: &["reversed", "start", "type", "compact"],
            host: &[],
        },
        Binding {
            interface: "HTMLOptGroupElement",
            native: &["disabled", "label"],
            host: &[],
        },
        Binding {
            interface: "HTMLOutputElement",
            native: output.leak(),
            host: &["validity", "labels", "htmlFor"],
        },
        Binding {
            interface: "HTMLParagraphElement",
            native: &["align"],
            host: &[],
        },
        Binding {
            interface: "HTMLParamElement",
            native: &["name", "value", "type", "valueType"],
            host: &[],
        },
        Binding {
            interface: "HTMLPictureElement",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "HTMLProgressElement",
            native: &["value", "max", "position"],
            host: &["labels"],
        },
        Binding {
            interface: "HTMLQuoteElement",
            native: &["cite"],
            host: &[],
        },
        Binding {
            interface: "HTMLSourceElement",
            native: &["src", "type", "srcset", "sizes", "media", "width", "height"],
            host: &[],
        },
        Binding {
            interface: "HTMLSpanElement",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "HTMLTableElement",
            native: &[
                "tBodies", "createTBody", "rows", "insertRow", "deleteRow",
                "align", "border", "frame", "rules", "summary", "width", "bgColor",
                "cellPadding", "cellSpacing",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLTableCaptionElement",
            native: &["align"],
            host: &[],
        },
        Binding {
            interface: "HTMLTableColElement",
            native: &["span", "align", "ch", "chOff", "vAlign", "width"],
            host: &[],
        },
        Binding {
            interface: "HTMLTableSectionElement",
            native: &["rows", "insertRow", "deleteRow", "align", "ch", "chOff", "vAlign"],
            host: &[],
        },
        Binding {
            interface: "HTMLTableRowElement",
            native: &[
                "rowIndex", "sectionRowIndex", "cells", "insertCell", "deleteCell",
                "align", "ch", "chOff", "vAlign", "bgColor",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLTableCellElement",
            native: &[
                "colSpan", "rowSpan", "headers", "cellIndex", "align", "axis", "height", "width", "ch",
                "chOff", "noWrap", "vAlign", "bgColor", "abbr", "scope",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLTimeElement",
            native: &["dateTime"],
            host: &[],
        },
        Binding {
            interface: "HTMLTitleElement",
            native: &["text"],
            host: &[],
        },
        Binding {
            interface: "HTMLTrackElement",
            native: &["kind", "src", "srclang", "label", "default", "readyState"],
            host: &[],
        },
        Binding {
            interface: "HTMLUListElement",
            native: &["compact", "type"],
            host: &[],
        },
        // Group 7b: ElementInternals and CustomStateSet (`element_internals`,
        // wrappers of the Window's store). The host members are the
        // facade's (the target's ValidityState, labels, constraint
        // validation, shadow root and the [SameObject] CustomStateSet).
        Binding {
            interface: "ElementInternals",
            native: &["setFormValue", "form", "setValidity"],
            host: &[
                "willValidate", "validity", "validationMessage", "checkValidity",
                "reportValidity", "labels", "states", "shadowRoot",
            ],
        },
        Binding {
            interface: "CustomStateSet",
            native: &["iterable", "size", "has", "add", "delete", "clear"],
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
        // Group 8, routed (`custom_element_registry`, core/html/custom over
        // dom's definitions; the Window store's registry keeps the script
        // half; the facade's `PrepareCustomElementRegistryMember`).
        Binding {
            interface: "CustomElementRegistry",
            native: &[
                "constructor", "define", "get", "getName", "whenDefined", "upgrade",
                "initialize",
            ],
            host: &[],
        },
        // The remaining html_tag_names.json5 interfaces (`other_elements`):
        // HTMLUnknownElement is the interface of a local name the factory
        // does not list; <dir>, <frame>, <frameset>, <marquee> and
        // <selectedcontent> get their own.
        Binding {
            interface: "HTMLUnknownElement",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "HTMLDirectoryElement",
            native: &["compact"],
            host: &[],
        },
        Binding {
            interface: "HTMLFrameElement",
            native: &[
                "name", "scrolling", "src", "frameBorder", "longDesc", "noResize",
                "marginHeight", "marginWidth",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLFrameSetElement",
            native: &["cols", "rows"],
            host: &[],
        },
        Binding {
            interface: "HTMLMarqueeElement",
            native: &[
                "behavior", "bgColor", "direction", "height", "hspace", "loop", "scrollAmount",
                "scrollDelay", "trueSpeed", "vspace", "width", "start", "stop",
            ],
            host: &[],
        },
        Binding {
            interface: "HTMLSelectedContentElement",
            native: &[],
            host: &[],
        },
        // The live collection table keeps the identity of the returned
        // Element or RadioNodeList and supplies its current members.
        Binding {
            interface: "HTMLFormControlsCollection",
            native: &[],
            host: &["namedItem"],
        },
        Binding {
            interface: "RadioNodeList",
            native: &[],
            host: &["value"],
        },
    ];
    let media = &[
        Binding {
            interface: "TextTrackList",
            native: &[],
            host: &["length", "AnonymousIndexedGetter", "getTrackById"],
        },
        Binding {
            interface: "TextTrack",
            native: &["kind", "label", "language", "id", "mode"],
            host: &["cues", "activeCues"],
        },
        Binding {
            interface: "TextTrackCueList",
            native: &[],
            host: &["length", "AnonymousIndexedGetter", "getCueById"],
        },
    ];
    let media_members = &[
        Binding {
            interface: "HTMLMediaElement",
            native: &[],
            host: &["textTracks"],
        },
        Binding {
            interface: "HTMLTrackElement",
            native: &[],
            host: &["track"],
        },
    ];
    webidl_codegen::GenerateReflectingBindingsWithPartials(
        core,
        &[("HTML_MEDIA", media)],
        &[("HTML_MEDIA_MEMBERS", media_members)],
    );
}
