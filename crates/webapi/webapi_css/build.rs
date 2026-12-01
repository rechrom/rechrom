// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/css at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; css_style_declaration.idl and
// font_face_set.idl are trimmed where marked "Rechrom") into
// $OUT_DIR/webidl.rs and the bootstrap installation of the bound
// interfaces into $OUT_DIR/webidl.js.
//
// `native` members are implemented by this area (`bindings::Dispatch` over
// a `CSSReceiver`); CSSStyleSheet.replace and FontFaceSet.load return their
// value and the facade settles the promise with the realm runtime
// (ToResolvedPromise), and `host` FontFaceSet.ready is the Document's
// ReadyProperty (`font_face_set::FontFaceSetDocument`). Members in neither
// list are not exposed yet (StyleSheet href, media and disabled, whose
// CSSOM state is not projected).
use webidl_codegen::Binding;

fn main() {
    webidl_codegen::GenerateBindings(&[
        // DocumentOrShadowRoot::styleSheets (style_sheet_list.cc).
        Binding {
            interface: "StyleSheetList",
            native: &["item", "length"],
            host: &[],
        },
        Binding {
            interface: "CSSStyleDeclaration",
            native: &[
                "cssText", "length", "item", "getPropertyValue", "getPropertyPriority",
                "setProperty", "removeProperty", "parentRule", "cssFloat",
            ],
            host: &[],
        },
        Binding {
            interface: "StyleSheet",
            native: &["type", "ownerNode", "parentStyleSheet", "title"],
            host: &[],
        },
        Binding {
            interface: "CSSStyleSheet",
            native: &[
                "constructor", "ownerRule", "cssRules", "insertRule", "deleteRule",
                "replace", "replaceSync", "rules", "addRule", "removeRule",
            ],
            host: &[],
        },
        Binding {
            interface: "CSSRuleList",
            native: &["item", "length"],
            host: &[],
        },
        Binding {
            interface: "CSSRule",
            native: &["type", "cssText", "parentRule", "parentStyleSheet"],
            host: &[],
        },
        // Group 7b: a projected style rule's selector (css_style_rule.cc
        // selectorText).
        Binding {
            interface: "CSSStyleRule",
            native: &["selectorText"],
            host: &[],
        },
        Binding {
            interface: "FontFaceSet",
            native: &["status", "check", "load"],
            host: &["ready"],
        },
        // The CSS namespace (css.idl, `css_namespace`): its operations
        // cross as `__idlStatic` calls.
        Binding {
            interface: "CSS",
            native: &["supports", "escape"],
            host: &[],
        },
    ]);
}
