// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/html at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; each file's header names its
// webidl_codegen adaptations) into $OUT_DIR/webidl.rs and the bootstrap
// installation of the bound interfaces into $OUT_DIR/webidl.js.
//
// `native` members are implemented by `bindings::HTMLElementBinding`;
// `host` members are installed by the generated bootstrap but still
// answered by the facade's dispatch (the options collection). Members in
// neither list keep their hand-written bootstrap script (ValidityState,
// text-control selection, form* URL reflection) or are not exposed yet;
// members behind a runtime feature Chromium does not ship stay unbound.
// The [HTMLConstructor] constructors are generated (constructHTMLElement).
use webidl_codegen::Binding;

const VALIDATION: [&str; 5] = [
    "willValidate",
    "validationMessage",
    "checkValidity",
    "reportValidity",
    "setCustomValidity",
];

fn main() {
    let input: Vec<&'static str> = [
        "accept", "alt", "dirName", "formTarget", "max", "min", "name", "pattern",
        "placeholder", "step", "defaultValue", "align", "useMap", "defaultChecked",
        "disabled", "formNoValidate", "multiple", "readOnly", "required", "webkitdirectory",
        "incremental", "checked", "indeterminate", "value", "form",
    ]
    .into_iter()
    .chain(VALIDATION)
    .collect();
    let select: Vec<&'static str> = [
        "disabled", "multiple", "required", "name", "form", "type", "item", "namedItem",
        "selectedIndex", "value",
    ]
    .into_iter()
    .chain(VALIDATION)
    .collect();
    webidl_codegen::GenerateBindings(&[
        Binding {
            interface: "HTMLInputElement",
            native: input.leak(),
            host: &[],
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
            host: &["options"],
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
                "alt", "srcset", "sizes", "useMap", "isMap", "name", "align", "border",
                "complete", "naturalWidth", "naturalHeight", "currentSrc",
            ],
            host: &[],
        },
        // Wave B2, prepared, not routed (`close_watcher::CloseWatcherBinding`
        // over the Window's store and the CloseWatcherHost door): the
        // window_webidl.js class still replaces the interface object.
        // oncancel / onclose (EventHandler) are commented out in the idl.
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
